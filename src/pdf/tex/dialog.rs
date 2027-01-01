//! The LaTeX choice of the note export dialog (TEX-016): the template set and kind, the fields of
//! the kind, the table of contents, the state of TeX, and the export as a job with Cancel; when it
//! fails, the readable errors and "Save the .tex" for someone who wants to debug it. The dialog
//! itself (`pdf::export_dialog`) shows the engine choice and calls [`TexExport::show`] for the rest.
//! A folder's dialog has the same choice, for the kinds that can hold a folder (BOOK-013).

use super::addon::Addon;
use super::book::{holds_a_folder, ONLY_ARTICLES_AND_BOOKS};
use super::compile::{CompileError, Options};
use super::engine::Engine;
use super::fit::{self, Fit};
use super::overflow::{glyphs_outside_the_page, text_outside_the_page};
use super::sets::{self, KindManifest, LogoStatus, Mapping, SetInfo};
use super::setup::Step;
use super::writer::{self, Document};
use crate::bibliography::format::Style;
use crate::busy::{self, Busy, Key};
use crate::clickable::CollapsingPointer;
use crate::clickable::ComboBoxPointer;
use crate::pdf::book::Enclosing;
use crate::pdf::export::ExportOptions;
use crate::pdf::export_dialog::{engine_note_row, EngineNote};
use crate::theme;
use eframe::egui::{self, Ui};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// What the dialog knows about TeX: set by the window every frame from what it found.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum TexStatus {
    /// The window is still looking.
    #[default]
    Checking,
    /// A TeX that can be used: "Using the TeX Live that Shale installs (LaTeX kernel 2025-11-01)".
    Ready(String),
    /// No TeX can be used, and why.
    Missing(String),
}

/// A PDF the job made.
pub struct Made {
    pub pdf: Vec<u8>,
    /// The set has no logo yet: the PDF has a placeholder and is not CI-conformant.
    pub placeholder_logo: bool,
    /// Embeds that were missing, as the writer said, then what the compile said (TEX-043).
    pub warnings: Vec<String>,
}

/// Why an export failed, and what is needed to try it by hand.
pub struct Failure {
    pub headline: String,
    /// `main.tex:12: Undefined control sequence.`, `package foo is missing`.
    pub problems: Vec<String>,
    pub log_tail: String,
    /// The document the writer made and its files: "Save the .tex" writes them.
    pub document: Arc<Document>,
    /// The set it was compiled against, for the command line in the saved folder.
    pub set_dir: PathBuf,
    /// The packages of Shale's list (`assets/tex/packages.txt`) whose files TeX did not find (TEX-052).
    pub missing: Box<[String]>,
}

impl Failure {
    /// A failure with nothing but what it says: no log, no document.
    pub fn said(headline: String) -> Failure {
        Failure { headline, problems: vec![], log_tail: String::new(), document: Arc::new(Document::default()), set_dir: PathBuf::new(), missing: Box::default() }
    }
}

/// The PDF export through LaTeX, as a task of the busy registry (JOB-018).
pub const TEX_EXPORT: Key = Key::new("tex-export");

/// A running export of the dialog, a task of the registry. Dropping it (the dialog closed, or
/// Cancel) stops LuaLaTeX.
pub struct ExportJob(pub(super) busy::Job<Result<Made, Box<Failure>>>);

impl Drop for ExportJob {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// The running fetch of the diagrams of a document, before it is written (EXT-393): none when it was cancelled. Dropping it stops the helper's call.
pub struct DiagramFetch(busy::Job<Option<crate::diagram_embed::Prepared>>);

impl Drop for DiagramFetch {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// A running compile of the guided setup's test page. Dropping it stops LuaLaTeX.
pub struct Job {
    pub(super) rx: Receiver<Result<Result<Made, Box<Failure>>, String>>,
    pub(super) cancel: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// The LaTeX part of the dialog of a note.
pub struct TexExport {
    /// The sets of the vault that have document kinds.
    pub sets: Vec<SetInfo>,
    /// The chosen set (an index into `sets`) and kind (its id).
    pub set: usize,
    pub kind: String,
    /// The note's name as a title and its properties: what the fields start from.
    title: String,
    props: Vec<(String, Vec<String>)>,
    /// The note's text (a folder's top note): what the list of kinds is marked from (TEX-064).
    text: String,
    /// What is in the field boxes, by key. A value is kept when the kind changes.
    pub values: BTreeMap<String, String>,
    pub status: TexStatus,
    pub job: Option<ExportJob>,
    /// The diagrams of the document being made: what was fetched of them, and the fetch while one runs.
    pub prepared: crate::diagram_embed::Prepared,
    pub fetch: Option<DiagramFetch>,
    /// How often the diagrams were fetched since Export was pressed: a file that keeps changing ends the export.
    pub fetch_rounds: u8,
    pub failure: Option<Failure>,
    /// "Save the .tex" was pressed: the window writes the folder.
    pub save_requested: bool,
    /// A "Set up…" button beside a missing TeX, set or logo was pressed: the window opens the
    /// guided setup (TEX-017) at this step.
    pub setup_requested: Option<Step>,
    /// The dialog of a folder: only the kinds of the article and book family (BOOK-013).
    pub folder: bool,
    /// The note's `latex-template:` names a set or kind the vault does not have, or one a folder
    /// cannot use: what was not found and what is used instead (TEX-033). Gone once the person picks a set or kind.
    pub template_warning: Option<String>,
    /// The LaTeX add-on that makes the PDF is not installed or is switched off (EXT-275): the note with the button that opens its page, kept up to date by the window. Export
    /// stays off until the add-on is there.
    pub addon: Option<EngineNote>,
    /// The button of that note was pressed: the window opens the page of this add-on (EXT-187, EXT-235).
    pub open_addon_asked: Option<String>,
    /// The engine in use is the managed TeX Live (set by the window every frame, TEX-052).
    pub managed: bool,
    /// The packages of the list that this engine lacks, when it is the managed one: a line with an
    /// Install button says so (TEX-052).
    pub missing: Vec<String>,
    /// The packages this document needs besides what every document has (a board: `geometry` and `tools`):
    /// while one of them is in `missing`, Export is off (TEX-052).
    pub needs: Vec<String>,
    /// Install was pressed: the window starts `tlmgr install` of [`TexExport::wanted_packages`].
    pub install_requested: bool,
    /// The install of the packages runs: what it is doing (set by the window).
    pub installing: Option<String>,
    /// Why the install of the packages failed.
    pub install_error: Option<String>,
    /// The note (or the folder's top note) names a bibliography file in its properties.
    own_bibliography: bool,
    /// The vault has a default bibliography in Settings (set by the window every frame, TEX-047).
    pub vault_bibliography: bool,
    /// The note is a chapter of a book and is exported on its own: its book's template and title page
    /// fields are what the fields start from (BOOK-031).
    enclosing: Option<Enclosing>,
    /// The fields that started with a value of the book note, and that value (BOOK-031): the box says
    /// "from the book" while it still holds it.
    from_book: BTreeMap<String, String>,
}

/// The choice a note's properties make: `latex-template: tuda/thesis` (a set and a kind).
pub fn note_choice(props: &[(String, Vec<String>)]) -> Option<(String, String)> {
    let v = props.iter().find(|(k, _)| k == "latex-template")?.1.first()?;
    let (set, kind) = v.split_once('/')?;
    Some((set.trim().to_string(), kind.trim().to_string()))
}

impl TexExport {
    /// The dialog for a note called `title` with this text, in a vault: the sets are read now;
    /// `prefer` is the set and kind to start on (the note's own choice, else the last one).
    pub fn new(vault: &Path, title: String, text: &str, prefer: Option<(String, String)>) -> TexExport {
        Self::build(vault, title, text, prefer, false, None)
    }

    /// The dialog for a note that is a chapter of `book` and is exported on its own (BOOK-031): the
    /// note's own properties win; what it lacks comes from the book note (its `latex-template:` and
    /// every field of the kind), and `title` is the book's.
    pub fn in_book(vault: &Path, title: String, text: &str, prefer: Option<(String, String)>, book: Enclosing) -> TexExport {
        Self::build(vault, title, text, prefer, false, Some(book))
    }

    /// The dialog of a folder's book called `title`; `text` is its top folder note, whose
    /// properties fill the fields (BOOK-015). Only kinds that can hold a folder can be chosen.
    pub fn for_folder(vault: &Path, title: String, text: &str, prefer: Option<(String, String)>) -> TexExport {
        Self::build(vault, title, text, prefer, true, None)
    }

    fn build(vault: &Path, title: String, text: &str, prefer: Option<(String, String)>, folder: bool, enclosing: Option<Enclosing>) -> TexExport {
        let sets: Vec<SetInfo> = sets::scan(vault).into_iter().filter_map(|e| e.info.ok()).filter(|s| !s.kinds.is_empty()).collect();
        let mut props = crate::markdown::front_matter_values(text);
        // a chapter without a template of its own uses its book's, so the warning of TEX-033 reads it too
        let own_template = props.iter().any(|(k, _)| k == "latex-template");
        let inherited_template = enclosing.as_ref().filter(|_| !own_template).and_then(|b| b.props.iter().find(|(k, _)| k == "latex-template")).cloned();
        props.extend(inherited_template);
        let mut t = TexExport {
            sets,
            set: 0,
            kind: String::new(),
            title,
            props,
            text: text.to_string(),
            values: BTreeMap::new(),
            status: TexStatus::default(),
            job: None,
            prepared: Default::default(),
            fetch_rounds: 0,
            fetch: None,
            failure: None,
            save_requested: false,
            setup_requested: None,
            folder,
            template_warning: None,
            addon: None,
            open_addon_asked: None,
            managed: false,
            missing: vec![],
            needs: vec![],
            install_requested: false,
            installing: None,
            install_error: None,
            own_bibliography: !crate::bibliography::resolve::property(text).is_empty(),
            vault_bibliography: false,
            enclosing,
            from_book: BTreeMap::new(),
        };
        let (set, kind) = prefer.unzip();
        if let Some(i) = set.and_then(|id| t.sets.iter().position(|s| s.id == id)) {
            t.set = i;
        }
        t.select_set(t.set, kind.as_deref());
        t.template_warning = t.unknown_template();
        t
    }

    /// What the note's `latex-template:` asks for that the vault does not have or a folder cannot
    /// use, and what the dialog uses instead (TEX-033, BOOK-013); None when it names nothing, or a
    /// set and kind that are there and can be used.
    fn unknown_template(&self) -> Option<String> {
        let raw = self.props.iter().find(|(k, _)| k == "latex-template")?.1.first()?.trim().to_string();
        let set = self.current_set()?;
        let using = format!("“{}” of “{}”", self.current_kind().map_or(self.kind.as_str(), |k| k.name.as_str()), set.meta.name);
        let Some((want_set, want_kind)) = note_choice(&self.props) else {
            return Some(format!("The note's latex-template “{raw}” names no kind (write it as set/kind): using {using} instead."));
        };
        match self.sets.iter().find(|s| s.id == want_set) {
            None => Some(format!("The note's latex-template asks for the set “{want_set}”, which this vault does not have: using {using} instead.")),
            Some(s) if !s.kinds.iter().any(|(id, _)| *id == want_kind) => Some(format!("The set “{}” has no kind “{want_kind}”, which the note's latex-template asks for: using {using} instead.", s.meta.name)),
            Some(s) => {
                let kind = s.kinds.iter().find(|(id, _)| *id == want_kind).map(|(_, k)| k)?;
                (!self.allows(kind)).then(|| format!("The note's latex-template asks for “{}”, which takes a single note, not a folder: using {using} instead.", kind.name))
            }
        }
    }

    /// How the note fits the kind `id` of the chosen set (TEX-064), for the mark in the list of kinds.
    /// A folder's top note only says which kind it was made for: its headings are not the book's.
    pub(super) fn fit_of(&self, id: &str, kind: &KindManifest) -> Option<Fit> {
        let set = self.current_set()?;
        let book_props = self.enclosing.as_ref().map_or(&[][..], |b| b.props.as_slice());
        match fit::fit_in_book(&self.text, book_props, &set.id, id, kind, &set.settings) {
            Fit::Fits | Fit::Missing(_) | Fit::TooLong(..) if self.folder => None,
            other => Some(other),
        }
    }

    /// The name of a kind in the list, with the mark of its fit in front (TEX-064).
    fn kind_label(&self, id: &str, kind: &KindManifest) -> String {
        match self.fit_of(id, kind) {
            Some(f) => format!("{} {}", f.mark(), kind.name),
            None => kind.name.clone(),
        }
    }

    pub fn current_set(&self) -> Option<&SetInfo> {
        self.sets.get(self.set)
    }

    pub fn current_kind(&self) -> Option<&KindManifest> {
        self.current_set()?.kinds.iter().find(|(id, _)| *id == self.kind).map(|(_, k)| k).filter(|k| self.allows(k))
    }

    /// Whether a kind can be chosen: any for a note, the article and book family for a folder.
    pub fn allows(&self, kind: &KindManifest) -> bool {
        !self.folder || holds_a_folder(kind)
    }

    /// Choose a set, and a kind of it (the first when it has none of that name); the fields of the
    /// kind get their values from the note.
    pub fn select_set(&mut self, i: usize, kind: Option<&str>) {
        self.set = i.min(self.sets.len().saturating_sub(1));
        let Some(set) = self.sets.get(self.set) else { return };
        // the kind asked for, else the one the test page uses (the publication, else an article), else
        // the first; of a folder's dialog, only one that can hold a folder
        let ok = |k: &&(String, KindManifest)| self.allows(&k.1);
        self.kind = kind.and_then(|k| set.kinds.iter().find(|(id, _)| id == k)).filter(ok).or_else(|| sets::test_kind(set).filter(ok)).or_else(|| set.kinds.iter().find(ok)).map(|(id, _)| id.clone()).unwrap_or_default();
        self.fill_fields();
    }

    pub fn select_kind(&mut self, id: &str) {
        if self.current_set().is_some_and(|s| s.kinds.iter().any(|(k, m)| k == id && self.allows(m))) {
            self.kind = id.to_string();
            self.fill_fields();
        }
    }

    /// The fields the kind has that nothing has been typed into yet start with the note's properties.
    fn fill_fields(&mut self) {
        let Some(kind) = self.current_kind() else { return };
        let fill: Vec<(String, String, bool)> = match &self.enclosing {
            Some(book) => writer::prefill_in_book(&self.props, &book.title, &book.props, kind),
            None => writer::prefill(&self.title, &self.props, kind).into_iter().map(|(k, v)| (k, v, false)).collect(),
        };
        let defaults = self.current_set().map(|s| s.settings.clone()).unwrap_or_default();
        for (k, v, inherited) in fill {
            // the author and the department of the set's settings start an empty field (TEX-018)
            let v = if v.is_empty() { writer::settings_default(&defaults, &k).unwrap_or(v) } else { v };
            if let std::collections::btree_map::Entry::Vacant(slot) = self.values.entry(k.clone()) {
                if inherited {
                    self.from_book.insert(k, v.clone());
                }
                slot.insert(v);
            }
        }
    }

    /// The line that says the vault has no template set, with the button of the guided setup.
    fn no_sets_note(&mut self, ui: &mut Ui, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        if self.sets.is_empty() {
            ui.horizontal_wrapped(|ui| {
                rec("no-sets", crate::theme::problem(ui, "This vault has no template sets yet: import one in Settings → Add-ons → LaTeX → Template sets."));
                if rec("setup:sets", ui.button("Set up…")).on_hover_text("The guided setup imports the templates").clicked() {
                    self.setup_requested = Some(Step::Templates);
                }
            });
        }
    }

    /// A line under a field that holds a value of the book note, for a chapter exported on its own (BOOK-031).
    fn inherited_line(&self, ui: &mut Ui, key: &str, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        if let Some(book) = self.inherited_from(key) {
            ui.label("");
            rec(&format!("from-book:{key}"), ui.label(egui::RichText::new(format!("from the book “{book}”")).color(theme::palette().muted)));
            ui.end_row();
        }
    }

    /// The title of the book a field's value comes from, while the box still holds the value of the
    /// book note (BOOK-031); none for a value of the note's own or one the person typed.
    pub fn inherited_from(&self, key: &str) -> Option<&str> {
        let book = self.enclosing.as_ref()?;
        let kept = self.from_book.get(key).filter(|v| self.values.get(key) == Some(*v))?;
        (!kept.is_empty()).then_some(book.title.as_str())
    }

    /// Where the setup starts when it opens by itself: the first of TeX and the sets that is
    /// missing (a missing logo is only pointed out, it does not open anything). While the window is
    /// still looking for a TeX nothing is known: the setup waits (it is asked again every frame), so a
    /// missing TeX is not mistaken for a ready one and the setup opens at step 1, not at the templates.
    pub fn auto_setup_step(&self) -> Option<Step> {
        match &self.status {
            TexStatus::Checking => None,
            TexStatus::Missing(_) => Some(Step::Tex),
            _ if self.sets.is_empty() => Some(Step::Templates),
            _ => None,
        }
    }

    /// The fields of the kind whose box still holds a placeholder such as `<Title>` (TEX-090), by
    /// label without its hint in parentheses. They are exported as they stand; the dialog says so.
    pub fn placeholder_fields(&self) -> Vec<String> {
        let Some(kind) = self.current_kind() else { return vec![] };
        let filled = |key: &str| self.values.get(key).is_some_and(|v| fit::is_placeholder(v));
        let name = |f: &sets::Field| {
            let label = if f.label.is_empty() { &f.key } else { &f.label };
            label.split_once(" (").map_or(label.as_str(), |(n, _)| n).to_string()
        };
        kind.fields.iter().filter(|f| filled(&f.key)).map(name).collect()
    }

    /// Whether the kind has a table of contents to switch on (TEX-009).
    pub fn kind_has_toc(&self) -> bool {
        self.current_kind().is_some_and(|k| matches!(k.mapping, Mapping::Article | Mapping::Book))
    }

    /// Whether a bibliography can be in effect: the note names a file or the vault has a default (TEX-047).
    pub fn has_bibliography(&self) -> bool {
        self.own_bibliography || self.vault_bibliography
    }

    /// Whether the kind has a place for the set's department logo (TEX-035).
    pub fn kind_shows_department_logo(&self) -> bool {
        self.current_kind().is_some_and(|k| !k.department_logo.is_empty())
    }

    pub fn working(&self) -> bool {
        self.job.is_some() || self.fetch.is_some()
    }

    /// Whether Export can be pressed: a TeX, a kind, no export running (in this dialog or in one
    /// that was closed while its export was still stopping, JOB-005).
    pub fn can_export(&self, busy: &Busy) -> bool {
        matches!(self.status, TexStatus::Ready(_)) && self.addon.is_none() && self.current_kind().is_some() && !self.working() && !busy.is_running(&TEX_EXPORT) && self.blocked_by().is_empty() && self.installing.is_none()
    }

    /// The packages this document needs that the managed TeX Live lacks: the compile would fail
    /// with "package ... is missing", so Export waits for the Install button (TEX-052).
    pub fn blocked_by(&self) -> Vec<&str> {
        self.needs.iter().map(String::as_str).filter(|n| self.missing.iter().any(|m| m == n)).collect()
    }

    /// What the Install button installs: the packages of the list the managed TeX Live lacks, and
    /// the ones the last compile found missing (nothing for a TeX of this computer).
    pub fn wanted_packages(&self) -> Vec<String> {
        let mut names = if self.managed { self.missing.clone() } else { vec![] };
        for m in self.failure.iter().filter(|_| self.managed).flat_map(|f| &f.missing) {
            if !names.contains(m) {
                names.push(m.clone());
            }
        }
        names
    }

    /// Compile a document against the chosen set as a task of the registry (TEX-004, JOB-018).
    /// False: a LaTeX export already runs, and nothing starts.
    pub fn start(&mut self, busy: &Busy, engine: Engine, addon: Addon, document: Document, notify: impl FnOnce() + Send + 'static) -> bool {
        let Some(set) = self.current_set().cloned() else { return true };
        let Some(mut task) = busy.begin(TEX_EXPORT, format!("Exporting “{}” to PDF with LaTeX…", self.title)) else { return false };
        self.failure = None;
        let (doc, cancel, progress) = (Arc::new(document), task.cancellable().flag(), task.labeller());
        self.job = Some(ExportJob(task.run(move || compile_job(&engine, &addon, &set, &doc, cancel, Some(progress)), notify)));
        true
    }

    /// Fetches the wanted diagrams as the first part of the export. False: a LaTeX export already runs.
    pub fn fetch_diagrams(&mut self, busy: &Busy, notify: impl FnOnce() + Send + 'static) -> bool {
        let Some(mut task) = busy.begin(TEX_EXPORT, format!("Exporting “{}” to PDF with LaTeX…", self.title)) else { return false };
        self.failure = None;
        self.fetch_rounds += 1;
        let (mut prepared, cancel) = (std::mem::take(&mut self.prepared), task.cancellable());
        let service = crate::diagram_embed::service();
        self.fetch = Some(DiagramFetch(task.run(move || prepared.fetch(&service, &|| cancel.is_cancelled()).then_some(prepared), notify)));
        true
    }

    /// True once, when the diagrams are there and the document is to be written.
    pub fn diagrams_fetched(&mut self) -> bool {
        let Some(got) = self.fetch.as_ref().and_then(|f| f.0.try_recv().ok()) else { return false };
        self.fetch = None;
        match got {
            Ok(Some(prepared)) => {
                self.prepared = prepared;
                true
            }
            Ok(None) => false,
            Err(crash) => {
                self.failure = Some(Failure::said(crash));
                false
            }
        }
    }

    /// What the finished job made, once; a failure is kept for the dialog to show.
    pub fn poll(&mut self) -> Option<Made> {
        let got = self.job.as_ref()?.0.try_recv().ok()?;
        self.job = None;
        match got {
            Ok(Ok(made)) => Some(made),
            Ok(Err(f)) => {
                self.failure = Some(*f);
                None
            }
            Err(crash) => {
                self.failure = Some(Failure::said(crash));
                None
            }
        }
    }

    /// The line "The managed TeX Live misses: geometry" with its Install button, what the install is
    /// doing, and why Export waits (TEX-052).
    fn packages_block(&mut self, ui: &mut Ui, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        let wanted = self.wanted_packages();
        if let Some(what) = &self.installing {
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new());
                rec("installing", ui.label(what));
            });
        } else if !wanted.is_empty() {
            ui.horizontal_wrapped(|ui| {
                rec("missing-packages", crate::theme::problem(ui, super::settings_ui::missing_line(&wanted)));
                if rec("install-packages", ui.button("Install")).on_hover_text(format!("tlmgr install {}", wanted.join(" "))).clicked() {
                    self.install_requested = true;
                }
            });
            let blocked = self.blocked_by();
            if !blocked.is_empty() {
                rec("blocked", crate::theme::prose(ui, muted_text(&format!("This document needs {}: install it, then export.", blocked.join(", ")))));
            }
        }
        if let Some(e) = &self.install_error {
            rec("install-error", crate::theme::problem(ui, e));
        }
    }

    /// The boxes of the thesis syntax (TEX-047): lists of figures and tables, the bibliography and
    /// the citation style; off and greyed for a kind that has no such pages.
    fn thesis_boxes(&self, ui: &mut Ui, opts: &mut ExportOptions, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        let floats = self.kind_has_toc();
        let named = self.has_bibliography();
        let choices = &mut opts.thesis;
        ui.add_enabled_ui(floats, |ui| {
            let (mut off_figures, mut off_tables, mut off_abbreviations, mut off_glossary, mut off_bibliography) = (false, false, false, false, false);
            let figures = if floats { &mut choices.list_of_figures } else { &mut off_figures };
            rec("list-of-figures", crate::clickable::pointer(ui.checkbox(figures, "List of figures"))).on_disabled_hover_text("This kind of document has no lists");
            let tables = if floats { &mut choices.list_of_tables } else { &mut off_tables };
            rec("list-of-tables", crate::clickable::pointer(ui.checkbox(tables, "List of tables"))).on_disabled_hover_text("This kind of document has no lists");
            let abbreviations = if floats { &mut choices.list_of_abbreviations } else { &mut off_abbreviations };
            rec("list-of-abbreviations", crate::clickable::pointer(ui.checkbox(abbreviations, "List of abbreviations")))
                .on_hover_text("After the contents; the entries of the abbreviations blocks. A line <!-- shale: list-of-abbreviations --> puts it elsewhere")
                .on_disabled_hover_text("This kind of document has no lists");
            let glossary = if floats { &mut choices.list_of_glossary } else { &mut off_glossary };
            rec("list-of-glossary", crate::clickable::pointer(ui.checkbox(glossary, "Glossary")))
                .on_hover_text("After the contents; the entries of the glossary blocks. A line <!-- shale: list-of-glossary --> puts it elsewhere")
                .on_disabled_hover_text("This kind of document has no lists");
            ui.add_enabled_ui(named, |ui| {
                let bibliography = if floats && named { &mut choices.bibliography } else { &mut off_bibliography };
                rec("bibliography", crate::clickable::pointer(ui.checkbox(bibliography, "Bibliography"))).on_disabled_hover_text("No bibliography is named: add the property bibliography: to the note, or choose one in Settings → Vault");
            });
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Citation style").color(theme::palette().muted));
            let shown = choices.style.map_or("from the note or the set", |s| s.name());
            let combo = egui::ComboBox::from_id_salt("export-tex-style").selected_text(shown).show_pointer(ui, |ui| {
                rec("style:default", crate::clickable::pointer(ui.selectable_value(&mut choices.style, None, "from the note or the set")));
                for s in Style::ALL {
                    rec(&format!("style:{}", s.name()), crate::clickable::pointer(ui.selectable_value(&mut choices.style, Some(s), s.name())));
                }
            });
            rec("style", combo.response);
        });
    }

    /// The notes above the choices: the LaTeX add-on is missing (EXT-275), there is no set yet.
    fn notes(&mut self, ui: &mut Ui, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        if let Some(note) = self.addon.clone() {
            if engine_note_row(ui, &note, "latex-addon", true, rec) {
                self.open_addon_asked = Some(note.addon);
            }
        }
        self.no_sets_note(ui, rec);
    }

    /// Show the choices: set, kind, fields, contents, the state of TeX and of the export.
    pub fn show(&mut self, ui: &mut Ui, opts: &mut ExportOptions, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        let muted = |t: &str| egui::RichText::new(t).color(theme::palette().muted);
        self.notes(ui, rec);
        if let Some(w) = &self.template_warning {
            rec("template-warning", crate::theme::problem(ui, w));
        }
        let busy = self.working();
        egui::Grid::new("export-tex-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            if busy {
                ui.disable();
            }
            {
                ui.label(muted("Template set"));
                let mut picked = None;
                let shown = self.current_set().map(|s| s.meta.name.clone()).unwrap_or_else(|| "none".into());
                let combo = egui::ComboBox::from_id_salt("export-tex-set").width(250.0).selected_text(shown).show_pointer(ui, |ui| {
                    for (i, s) in self.sets.iter().enumerate() {
                        if rec(&format!("set:{}", s.id), ui.selectable_label(self.set == i, &s.meta.name)).clicked() {
                            picked = Some(i);
                        }
                    }
                });
                rec("set", combo.response);
                if let Some(i) = picked {
                    self.select_set(i, None);
                    self.template_warning = None;
                }
                ui.end_row();

                ui.label(muted("Kind"));
                let mut picked = None;
                let shown = self.current_kind().map(|k| self.kind_label(&self.kind, k)).unwrap_or_else(|| "none".into());
                let combo = egui::ComboBox::from_id_salt("export-tex-kind").width(250.0).height(360.0).selected_text(shown).show_pointer(ui, |ui| {
                    for (id, k) in self.current_set().map(|s| s.kinds.clone()).unwrap_or_default() {
                        // a folder's dialog greys the kinds that cannot hold a folder, and says why
                        let label = ui.add_enabled(self.allows(&k), egui::Button::selectable(self.kind == id, self.kind_label(&id, &k)));
                        let hover = match self.fit_of(&id, &k) {
                            Some(f) => format!("{}\n{}", k.description, f.hover()),
                            None => k.description.clone(),
                        };
                        if rec(&format!("kind:{id}"), label).on_hover_text(hover).on_disabled_hover_text(ONLY_ARTICLES_AND_BOOKS).clicked() {
                            picked = Some(id);
                        }
                    }
                });
                rec("kind", combo.response);
                if let Some(id) = picked {
                    self.select_kind(&id);
                    self.template_warning = None;
                }
                ui.end_row();

                let fields = self.current_kind().map(|k| k.fields.clone()).unwrap_or_default();
                for f in fields {
                    let label = if f.label.is_empty() { f.key.clone() } else { f.label.clone() };
                    ui.label(muted(&format!("{label}{}", if f.required { " *" } else { "" })));
                    let hint = if f.default.is_empty() { String::new() } else { format!("{} if empty", f.default) };
                    let value = self.values.entry(f.key.clone()).or_default();
                    rec(&format!("field:{}", f.key), ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(250.0)));
                    ui.end_row();
                    self.inherited_line(ui, &f.key, rec);
                }
                ui.label(muted("Include"));
                ui.vertical(|ui| {
                    let toc = self.kind_has_toc();
                    ui.add_enabled_ui(toc, |ui| {
                        // a kind without a table of contents shows the box off and greyed
                        let mut off = false;
                        let on = if toc { &mut opts.toc } else { &mut off };
                        rec("toc", crate::clickable::pointer(ui.checkbox(on, "Table of contents"))).on_disabled_hover_text("This kind of document has no table of contents");
                    });
                    let on = toc && opts.toc;
                    crate::pdf::export_dialog::toc_break_box(ui, opts, on, rec);
                    crate::pdf::export_dialog::break_before_box(ui, opts, toc, rec);
                    crate::pdf::export_dialog::embed_boxes(ui, opts, "Embedded pictures, drawings and PDFs", rec);
                    rec("web-images", crate::clickable::pointer(ui.checkbox(&mut opts.web_images, "Include images from the web")))
                        .on_hover_text("Downloads the images that the note links from the web and prints them. Off: they stay links.");
                    self.thesis_boxes(ui, opts, rec);
                    // the set's department logo (TEX-035): off and greyed for a kind that has no place for it
                    if self.current_set().is_some_and(|s| s.department_logo.is_some()) {
                        let shows = self.kind_shows_department_logo();
                        ui.add_enabled_ui(shows, |ui| {
                            let mut off = false;
                            let on = if shows { &mut opts.department_logo } else { &mut off };
                            rec("department-logo", crate::clickable::pointer(ui.checkbox(on, "Department logo"))).on_disabled_hover_text("This kind does not show a department logo");
                        });
                    }
                });
                ui.end_row();
            }
        });
        if let Some(sentence) = self.current_kind().and_then(|k| self.fit_of(&self.kind, k)).and_then(|f| f.too_long()) {
            rec("too-long", crate::theme::problem(ui, sentence));
        }
        let unfilled = self.placeholder_fields();
        if !unfilled.is_empty() {
            rec("placeholders", crate::theme::problem(ui, format!("Still a placeholder: {}. It goes into the PDF as it stands; type the value in its box, or in the note's properties.", unfilled.join(", "))));
        }
        if self.folder {
            rec("folder-kinds", ui.label(muted(&format!("{ONLY_ARTICLES_AND_BOOKS}."))));
        }
        match &self.status {
            TexStatus::Checking => {
                rec("tex-status", ui.label(muted("Looking for a TeX…")));
            }
            TexStatus::Ready(t) => {
                rec("tex-status", crate::theme::prose(ui, muted(t)));
            }
            TexStatus::Missing(why) => {
                ui.horizontal_wrapped(|ui| {
                    rec("tex-status", crate::theme::problem(ui, "No TeX: install it in Settings → Add-ons → LaTeX"));
                    if rec("setup:tex", ui.button("Set up…")).on_hover_text("The guided setup installs TeX for you").clicked() {
                        self.setup_requested = Some(Step::Tex);
                    }
                });
                crate::theme::prose(ui, muted(why));
            }
        }
        if let (Some(set), Some(kind)) = (self.current_set(), self.current_kind()) {
            if kind.logo && set.logo == LogoStatus::Missing {
                ui.horizontal_wrapped(|ui| {
                    rec(
                        "logo-warning",
                        crate::theme::problem(
                            ui,
                            "The set's logo is missing: the PDF shows a flat grey rectangle where the university's logo goes and is not CI-conformant. Choose the logo in Settings → Add-ons → LaTeX → Template sets → Choose logo…",
                        ),
                    );
                    if rec("setup:logo", ui.button("Set up…")).on_hover_text("The guided setup asks for the logo").clicked() {
                        self.setup_requested = Some(Step::Logo);
                    }
                });
            }
        }
        self.packages_block(ui, rec);
        if self.working() {
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new());
                rec("working", ui.label("Compiling with LuaLaTeX… Cancel stops it."));
            });
        }
        if let Some(f) = &self.failure {
            crate::theme::problem(ui, &f.headline);
            if self.managed && !f.missing.is_empty() {
                rec("missing-pointer", crate::theme::problem(ui, format!("{} of Shale's package list {} not in the managed TeX Live: press Install above.", f.missing.join(", "), if f.missing.len() == 1 { "is" } else { "are" })));
            }
            for p in f.problems.iter().take(6) {
                rec("problem", ui.label(egui::RichText::new(p).monospace()));
            }
            if !f.log_tail.is_empty() {
                egui::CollapsingHeader::new("The end of the log").show_pointer(ui, |ui| {
                    ui.label(egui::RichText::new(&f.log_tail).monospace());
                });
            }
            if !f.document.tex.is_empty() && rec("save-tex", ui.button("Save the .tex")).on_hover_text("Write main.tex and its pictures into a folder next to the PDF, to debug it with your own TeX").clicked() {
                self.save_requested = true;
            }
        }
    }
}

fn muted_text(t: &str) -> egui::RichText {
    egui::RichText::new(t).color(theme::palette().muted)
}

/// Compile a written document against a set as a job (TEX-004); the export dialog and the test
/// page of the guided setup (TEX-017) both run it.
pub fn spawn_compile(engine: Engine, addon: Addon, set: SetInfo, doc: Arc<Document>, notify: impl FnOnce() + Send + 'static) -> Job {
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    let rx = crate::jobs::spawn(move || compile_job(&engine, &addon, &set, &doc, c, None), notify);
    Job { rx, cancel }
}

/// Compile a written document against a set and turn the answer into what the dialog needs.
fn compile_job(engine: &Engine, addon: &Addon, set: &SetInfo, doc: &Arc<Document>, cancel: Arc<AtomicBool>, progress: Option<busy::Labeller>) -> Result<Made, Box<Failure>> {
    let files: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let fail = |e: CompileError| {
        let mut missing: Vec<String> = vec![];
        for pkg in e.problems.iter().filter_map(|p| p.missing.as_deref()).filter_map(super::engine::package_of_file) {
            if !missing.iter().any(|m| m == pkg) {
                missing.push(pkg.to_string());
            }
        }
        Failure { headline: e.headline.clone(), problems: e.problems.iter().map(|p| p.text()).collect(), log_tail: e.log_tail, document: doc.clone(), set_dir: set.dir.clone(), missing: missing.into() }
    };
    // the ticket of the add-on is made here, in the job: it makes folders and runs no program
    let compiler = addon.compiler(engine).map_err(|why| Box::new(fail(CompileError::said(format!("The LaTeX add-on could not be started ({why})")))))?;
    match sets::compile_with_set(set, &doc.tex, &files, &Options { cancel: Some(cancel), fonts: doc.fonts.clone(), progress, compiler, ..Options::default() }) {
        Ok(out) => {
            let mut warnings: Vec<String> = doc.warnings.iter().cloned().chain(out.output.warnings).collect();
            let too_many = too_many_pages(page_count(&out.output.pdf), doc.max_pages);
            // a page count that is fine can still hide text below the page (TEX-107)
            let cut_off = if too_many.is_some() { None } else { text_outside_the_page(glyphs_outside_the_page(&out.output.pdf), doc.max_pages) };
            warnings.extend(too_many.into_iter().chain(cut_off));
            Ok(Made { pdf: out.output.pdf, placeholder_logo: out.placeholder_logo, warnings })
        }
        Err(e) => Err(Box::new(fail(e))),
    }
}

/// How many pages a PDF has; none when it cannot be read.
pub(super) fn page_count(pdf: &[u8]) -> Option<usize> {
    hayro::hayro_syntax::Pdf::new(pdf.to_vec()).ok().map(|d| d.pages().len())
}

/// What the export says when a kind of one or a few pages (`max` pages, 0: no limit) came out
/// longer (TEX-094).
pub(super) fn too_many_pages(pages: Option<usize>, max: usize) -> Option<String> {
    let pages = pages.filter(|&n| max > 0 && n > max)?;
    Some(format!("The PDF has {pages} pages, but this kind has {max}: the note is too long for it. Shorten the note, or choose a kind of several pages."))
}

/// The `README.txt` of a saved `.tex` (TEX-016): the command that points `TEXINPUTS` at the set's
/// `tex` folder (`tex_dir`, the trailing `//` searches its folders) for the system, which is
/// `windows` here so both forms can be tested: cmd and PowerShell take no `VAR=… command`, and
/// kpathsea separates with `;` there (`compile::SEARCH_PATH_SEP`).
pub(crate) fn readme_text(tex_dir: &str, windows: bool) -> String {
    let how = if windows {
        format!("In cmd:\n\n  set \"TEXINPUTS={tex_dir}//;\"\n  lualatex main.tex\n\nIn PowerShell:\n\n  $env:TEXINPUTS=\"{tex_dir}//;\"\n  lualatex main.tex\n")
    } else {
        format!("  TEXINPUTS=\"{tex_dir}//:\" lualatex main.tex\n")
    };
    format!(
        "This is what Shale wrote for the export that failed: main.tex and the files it uses.\n\nTo compile it with your own TeX, point TEXINPUTS at the template set (the trailing // searches its folders), then run LuaLaTeX and biber:\n\n{how}\nIf the set needs a logo (tuda_logo.pdf) that is not in its logo folder, put a PDF of that name next to main.tex.\n"
    )
}

/// "Save the .tex": `main.tex` and its pictures in a folder next to the PDF (`name-tex`), and a
/// note on how to compile it with the template set. Returns the folder.
/// A place in the vault is written under the lock on its files that the caller holds (`place`, SYNC-149).
pub fn save_tex(failure: &Failure, vault: &Path, place: crate::vault::ExportPlace) -> Result<PathBuf, String> {
    let pdf_path = place.file();
    let stem = pdf_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
    let dir = pdf_path.with_file_name(format!("{stem}-tex"));
    crate::git::drives::refuse_write(vault, &dir).and_then(|()| crate::fsutil::make_dirs_for(vault, &dir)).map_err(|e| format!("The folder {} could not be made: {e}", dir.display()))?;
    let write = |name: &str, bytes: &[u8]| crate::fsutil::write_atomic(&dir.join(name), bytes).map_err(|e| format!("{name} could not be written: {e}"));
    write("main.tex", failure.document.tex.as_bytes())?;
    for (name, bytes) in &failure.document.files {
        write(name, bytes)?;
    }
    let readme = readme_text(&failure.set_dir.join("tex").display().to_string(), cfg!(windows));
    write("README.txt", readme.as_bytes())?;
    Ok(dir)
}
