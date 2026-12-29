//! The window's side of the bibliography (EDIT-123, JOB-039): which `.bib` files the open note and
//! the vault's default ask for, the step that reads them in the background, and the bibliography in
//! effect for the open note. The editor and the reading view take the document of the open note
//! (its numbers, the bibliography, the formatted citations) from [`ShaleApp::thesis_view`] (#646).

use super::{ShaleApp, View};
use crate::bibliography::resolve::{self, Wanted};
use crate::bibliography::Effect;
use crate::thesis::{Book, View as Thesis};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The files the window asks for now.
pub(crate) struct Needs {
    /// the vault's default (Settings), also when the open note names its own
    pub default: Wanted,
    /// the open note's path and its files (its property, else the default)
    pub note: Option<(PathBuf, Wanted)>,
}

/// What the window keeps of the thesis document of the open note (#646).
#[derive(Default)]
pub(crate) struct ThesisState {
    /// the book of the note it was last asked about, and what that was worked out for
    book: Mutex<Option<(BookKey, Option<Arc<Book>>)>>,
    /// the last view and what it was made for
    view: Option<(ViewKey, Arc<Thesis>)>,
    /// the revision of the open note's text that holds no citation, label or glossary block, and whether the bibliography was in effect for
    /// the formatted citations then: kept from a key to the next by looking at the bytes the key changed only (EDIT-292)
    pub(crate) quiet: Option<(u64, bool)>,
    /// the numbers the book gives the headings of the notes the outline and the link preview ask about (BOOK-025), by note
    numbers: Mutex<std::collections::HashMap<PathBuf, KeptNumbers>>,
}

/// The numbers of the headings of a note by line (see [`crate::thesis::View::heading_numbers`]).
pub(crate) type HeadingNumbers = std::collections::HashMap<usize, String>;

/// The numbers kept for a note, and what they were made for.
type KeptNumbers = (NumbersKey, Option<Arc<HeadingNumbers>>);

/// What the numbers a book gives a note's headings are made for: its text and the state of the vault.
#[derive(PartialEq)]
struct NumbersKey {
    /// the revision of the open note's text, or the hash of the text of a note that is not open
    text: (bool, u64),
    generation: u64,
    files: usize,
    folders: usize,
}

/// What the book of a note depends on: the note, the size of the vault's file tree and the
/// properties of the note itself and of the folder notes above it, whose properties (`bibliography:`, `print-include-books:`)
/// decide whether and how it is in a book (#781).
#[derive(PartialEq)]
struct BookKey(PathBuf, usize, usize, u64, u64);

/// What a [`Thesis`] view is made for: the note, its text, the vault's state, the bibliography in
/// effect and whether the citations are formatted.
#[derive(PartialEq)]
struct ViewKey {
    rel: PathBuf,
    text: u64,
    generation: u64,
    bib: u64,
    format: bool,
}

/// The files, the problems and the read state of a bibliography in effect, as a number: it changes when a file was read again.
fn fingerprint(effect: &Effect) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (rel, index) in &effect.files {
        rel.hash(&mut h);
        Arc::as_ptr(index).hash(&mut h);
    }
    (effect.loading, &effect.messages).hash(&mut h);
    h.finish()
}

impl ShaleApp {
    /// The thesis book that `rel` is a note of (ADR-0039 §5: one bibliography per book), if any.
    pub(crate) fn thesis_book(&self, rel: &Path) -> Option<Arc<Book>> {
        let vault = self.vault.as_ref()?;
        // asked for by every part of every frame: the front matter as written is hashed, not read into properties and printed (PERF-055)
        let own = self.notes.get(rel).map_or(0, |d| crate::fold_ui::hash_of(crate::markdown::front_matter_head(&d.text)));
        // the front matter of the notes that can be the folder note of a folder above (BOOK-002): `index`, `README` and the folder's own name
        let above: Vec<String> = rel
            .ancestors()
            .skip(1)
            .filter(|d| !d.as_os_str().is_empty())
            .flat_map(|dir| {
                let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ["index", "Index", "README", "readme", "Readme"].into_iter().map(str::to_string).chain([name]).map(move |stem| dir.join(format!("{stem}.md")))
            })
            .filter_map(|p| self.notes.get(&p).map(|d| d.text.clone()).or_else(|| vault.notes.get(&p).map(|n| n.text.clone())).map(|t| format!("{}{}", p.display(), crate::markdown::front_matter_head(&t))))
            .collect();
        let key = BookKey(rel.to_path_buf(), vault.files.len(), vault.folders.len(), own, crate::fold_ui::hash_of(&above.join("\u{1}")));
        let mut cache = self.thesis.book.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, book)) = cache.as_ref().filter(|(k, _)| *k == key) {
            return book.clone();
        }
        let text = |p: &Path| self.notes.get(p).map(|d| d.text.clone()).or_else(|| vault.notes.get(p).map(|n| n.text.clone())).unwrap_or_default();
        let book = Book::of(vault, rel, &text).map(Arc::new);
        *cache = Some((key, book.clone()));
        book
    }

    /// What the vault's default and the note in the focused pane ask for; `None` without a vault.
    pub(crate) fn bib_needs(&self) -> Option<Needs> {
        let vault = self.vault.as_ref()?;
        let default = self.vdata.settings.bibliography.as_str();
        let note = match self.current_tab().map(|t| &t.view) {
            Some(View::Note(rel)) => self.notes.get(rel).map(|d| (rel.as_path(), d.text.as_str())),
            _ => None,
        };
        // in a book only the top folder note's property counts (ADR-0039 §5)
        let wanted = |rel: &Path, text: &str| match self.thesis_book(rel) {
            Some(book) => {
                let top = self.notes.get(&book.top).map(|d| d.text.clone()).or_else(|| vault.notes.get(&book.top).map(|n| n.text.clone())).unwrap_or_default();
                resolve::wanted_book(vault, Some((&book.top, &top)), default)
            }
            None => resolve::wanted(vault, Some((rel, text)), default),
        };
        Some(Needs { default: resolve::wanted(vault, None, default), note: note.map(|(rel, text)| (rel.to_path_buf(), wanted(rel, text))) })
    }

    /// Read what is asked for and has changed since it was read (a task of the busy registry).
    pub fn bib_tick(&mut self, ctx: &egui::Context) {
        let Some(needs) = self.bib_needs() else { return };
        let files: Vec<&Path> = needs.default.files.iter().chain(needs.note.iter().flat_map(|(_, w)| w.files.iter())).map(PathBuf::as_path).collect();
        let Some(vault) = self.vault.as_ref() else { return };
        let ctx = ctx.clone();
        self.bib.tick(vault, &self.busy, &files, &move || ctx.request_repaint());
    }

    /// The bibliography in effect for the vault's default.
    pub(crate) fn bib_default_effect(&self) -> Effect {
        self.bib_needs().map(|n| self.bib.effect(&n.default)).unwrap_or_default()
    }

    /// The open note's name and text, and the bibliography in effect for it.
    pub(crate) fn bib_note_effect(&self) -> Option<(String, String, Effect)> {
        let (rel, wanted) = self.bib_needs()?.note?;
        let text = self.notes.get(&rel)?.text.clone();
        Some((rel.file_name()?.to_string_lossy().into_owned(), text, self.bib.effect(&wanted)))
    }
}

impl ThesisState {
    /// A key of the text box changed the text of the open note `rel` (`doc`) from the revision `before`: the vault's index follows the bytes it
    /// changed, and a note with nothing for the thesis stays so when those bytes hold nothing for it (EDIT-291, EDIT-292).
    /// [`Self::after_key`] on the window's index; typing is no change that a move has to scan again for (VAULT-072).
    pub(crate) fn after_typing(&mut self, vault: &mut crate::vault::watched::Watched<Option<crate::vault::Vault>>, (rel, doc): (&Path, &super::NoteDoc), editor: &mut crate::editor::NoteEditor, before: u64) {
        if let Some(vault) = vault.for_typing(rel) {
            self.after_key(vault, (rel, doc), editor, before);
        }
    }

    pub(crate) fn after_key(&mut self, vault: &mut crate::vault::Vault, (rel, doc): (&Path, &super::NoteDoc), editor: &mut crate::editor::NoteEditor, before: u64) {
        // (a region that does not fit the text is none: the whole note is read again)
        let region = editor.take_edit_region().filter(|r| doc.text.get(r.new.clone()).is_some());
        if let (Some((rev, flag)), Some(r)) = (self.quiet, &region) {
            let piece = &doc.text[r.new.clone()];
            self.quiet = (rev == before && !crate::markdown::citations::may_hold_tokens(piece, flag) && !crate::thesis::glossary::may_have_blocks(piece)).then_some((doc.text.rev(), flag));
        }
        vault.set_note_text_in(rel, &doc.text, region, Some((before, doc.text.rev())));
    }
}

impl ShaleApp {
    /// The thesis document of the note `rel` (its numbers, bibliography and, with `format`, its
    /// formatted citations), made again when the text, the vault or the bibliography changed.
    pub(crate) fn thesis_view(&mut self, rel: &Path, format: bool) -> Arc<Thesis> {
        let Some(vault) = self.vault.as_ref() else { return Arc::default() };
        let Some(doc) = self.notes.get(rel) else { return Arc::default() };
        let effect = match self.bib_needs().and_then(|n| n.note) {
            Some((r, wanted)) if r == rel => self.bib.effect(&wanted),
            _ => Effect::default(),
        };
        // the other notes of a book count (their texts, titles and the files of the book): any change of the vault but a key or a save in
        // this note makes it again. A note that stands alone reads nothing but its own text and the bibliography (PERF-034)
        let generation = if self.thesis_book(rel).is_some() { vault.generation_without(rel) } else { 0 };
        let key = ViewKey { rel: rel.to_path_buf(), text: doc.text.rev(), generation, bib: fingerprint(&effect), format };
        if let Some((_, view)) = self.thesis.view.as_ref().filter(|(k, _)| *k == key) {
            return view.clone();
        }
        // a note with nothing the thesis rules read, and no book, has no thesis to build: not even a scan of the text for it (EDIT-292)
        let (flag, rev, alone) = (format && effect.in_effect(), doc.text.rev(), self.thesis_book(rel).is_none());
        let quiet = alone && (self.thesis.quiet == Some((rev, flag)) || !crate::markdown::citations::may_hold_tokens(&doc.text, flag) && !crate::thesis::glossary::may_have_blocks(&doc.text));
        let view = if quiet { Thesis { bib: effect, ..Thesis::default() } } else { self.build_thesis(rel, &doc.text, effect, format) };
        self.thesis.quiet = quiet.then_some((rev, flag));
        let view = Arc::new(view);
        self.thesis.view = Some((key, view.clone()));
        view
    }

    /// The numbers the book of `rel` gives the headings of the note, by line (BOOK-025): the ones
    /// the exports print, for the outline and the link preview. None when the note stands alone (its
    /// own numbers count). Kept per note until its text or the vault changes, so a frame costs one hash.
    pub(crate) fn book_heading_numbers(&self, rel: &Path) -> Option<Arc<HeadingNumbers>> {
        let vault = self.vault.as_ref()?;
        let (text, stamp) = match self.notes.get(rel) {
            Some(d) => (d.text.as_str(), (true, d.text.rev())),
            None => vault.notes.get(rel).map(|n| (n.text.as_str(), (false, crate::fold_ui::hash_of(&n.text))))?,
        };
        let key = NumbersKey { text: stamp, generation: vault.generation, files: vault.files.len(), folders: vault.folders.len() };
        let mut cache = self.thesis.numbers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, numbers)) = cache.get(rel).filter(|(k, _)| *k == key) {
            return numbers.clone();
        }
        // a note with no book is nothing to work out: no `Book`, no labels
        let numbers = self.thesis_book(rel).and_then(|_| self.build_thesis(rel, text, Effect::default(), false).heading_numbers().cloned()).map(Arc::new);
        if cache.len() > 32 {
            cache.clear();
        }
        cache.insert(rel.to_path_buf(), (key, numbers.clone()));
        numbers
    }

    /// The thesis document of `rel`, whose text is `own`.
    fn build_thesis(&self, rel: &Path, own: &str, effect: Effect, format: bool) -> Thesis {
        let Some(vault) = self.vault.as_ref() else { return Thesis::default() };
        let book = self.thesis_book(rel);
        // a note with no `@` and no label is nothing the thesis rules read, and it stands alone: no work
        match &book {
            None if !crate::markdown::citations::may_hold_tokens(own, format && effect.in_effect()) && !crate::thesis::glossary::may_have_blocks(own) => Thesis { bib: effect, ..Thesis::default() },
            None => Thesis::build(None, &[own], 0, own, effect, format),
            Some(book) => {
                let text_of = |p: &Path| -> &str {
                    if p == rel {
                        own
                    } else {
                        self.notes.get(p).map(|d| d.text.as_str()).or_else(|| vault.notes.get(p).map(|n| n.text.as_str())).unwrap_or("")
                    }
                };
                let texts: Vec<&str> = book.notes.iter().map(|(p, _)| text_of(p)).collect();
                let index = book.notes.iter().position(|(p, _)| p == rel).unwrap_or(0);
                Thesis::build(Some(book.clone()), &texts, index, text_of(&book.top), effect, format)
            }
        }
    }
}
