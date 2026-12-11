//! The thesis document of a note or a book as the editor and the reading view see it (ADR-0039,
//! #646): the numbers of its labels (EDIT-128), the bibliography in effect (EDIT-123), the
//! language, the style, where the captions stand, and the citations as the style formats them
//! (EDIT-127). [`View::build`] makes it from texts, so the built-in PDF and the site (#648) can
//! take the same.

use super::glossary::Glossary;
use super::Lang;
use crate::bibliography::format::{self, Reference, Style};
use crate::bibliography::Effect;
use crate::markdown::citations::{self, Group, Kind, Target, Token};
use crate::markdown::labels::Entry;
use crate::markdown::labels::{self, Labels, Role, Source};
use crate::pdf::book as plan;
use crate::vault::Vault;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the caption of figures and tables stands (ADR-0039 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionAt {
    Above,
    Below,
}

/// The caption positions of a document: the properties `figure-caption:` and `table-caption:`
/// (`above` or `below`) of the note or the top folder note, else tables above and figures below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Captions {
    pub figure: CaptionAt,
    pub table: CaptionAt,
}

impl Captions {
    pub fn of(top: &str) -> Captions {
        let at = |key: &str, default: CaptionAt| match crate::markdown::front_matter_values(top).into_iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first().map(|s| s.trim().to_lowercase())).as_deref() {
            Some("above" | "top") => CaptionAt::Above,
            Some("below" | "bottom") => CaptionAt::Below,
            _ => default,
        };
        Captions { figure: at("figure-caption", CaptionAt::Below), table: at("table-caption", CaptionAt::Above) }
    }
}

/// The notes of a thesis book in reading order, found by [`Book::of`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Book {
    pub dir: PathBuf,
    /// The top folder note: its properties are the book's (`bibliography:`, `float-numbering:`, …).
    pub top: PathBuf,
    /// every printed note; the flag says it is a chapter (not the introduction or the note of a part)
    pub notes: Vec<(PathBuf, bool)>,
    /// the number each note is printed with as the export counts it (`2.1` for a chapter of a part, a letter
    /// for an appendix, none for the rest), parallel to `notes`; empty: the chapters are counted 1, 2, 3
    pub counts: Vec<Option<String>>,
}

/// The properties of the top folder note that make a folder a thesis book.
const BOOK_PROPERTIES: [&str; 3] = ["bibliography", "float-numbering", "citation-style"];

impl Book {
    /// The book that `rel` is a note of: the highest folder above it whose folder note has a
    /// property of a thesis (`bibliography:`, `float-numbering:`, `citation-style:`) and that
    /// prints `rel` (BOOK-001). `None` for a note that stands alone. `text` gives the text of a note.
    pub fn of(vault: &Vault, rel: &Path, text: &dyn Fn(&Path) -> String) -> Option<Book> {
        let mut dirs: Vec<&Path> = rel.ancestors().skip(1).filter(|d| !d.as_os_str().is_empty()).collect();
        dirs.reverse();
        dirs.into_iter().find_map(|dir| {
            let book = plan::plan(vault, dir).ok()?;
            let top = book.note.clone()?;
            let top_text = text(&top);
            let has = crate::markdown::front_matter_values(&top_text).iter().any(|(k, _)| BOOK_PROPERTIES.contains(&k.as_str()));
            // an enclosing book that prints its books of their own as parts (`print-include-books`, BOOK-026): the notes of such a
            // book are numbered as the export numbers them, inside the enclosing book's parts (#773)
            let book = if crate::pdf::export::include_books_property(&top_text) { plan::plan_with(vault, dir, true).ok()? } else { book };
            if let Some(nested) = nested_of(&book.items, "", rel) {
                return Some(nested);
            }
            let (notes, counts) = Book::reading_order(&book);
            (has && notes.iter().any(|(n, _)| n == rel)).then(|| Book { dir: dir.to_path_buf(), top, notes, counts })
        })
    }

    /// The printed notes in reading order, each with whether it is a chapter, and the numbers the
    /// export prints them with (BOOK-006, PDF-033). A book of its own that is printed as a part is no note of this book.
    fn reading_order(book: &plan::Plan) -> (Vec<(PathBuf, bool)>, Vec<Option<String>>) {
        let mut out: Vec<(PathBuf, bool)> = book.intro.iter().map(|n| (n.clone(), false)).collect();
        let mut counts: Vec<Option<String>> = out.iter().map(|_| None).collect();
        walk(&book.items, "", &mut out, &mut counts);
        (out, counts)
    }
}

/// The notes of `items` below the number `prefix`, as the export counts them (BOOK-006, PDF-033): a chapter of front matter has
/// no number, an appendix chapter a letter, the others and the parts count. A book of its own that the export prints as a part is
/// counted, but its notes are its own book's (BOOK-026).
fn walk(items: &[plan::Item], prefix: &str, out: &mut Vec<(PathBuf, bool)>, counts: &mut Vec<Option<String>>) {
    for (item, number) in numbered(items, prefix) {
        match item {
            plan::Item::Chapter(c) => {
                out.push((c.rel.clone(), true));
                counts.push(number);
            }
            plan::Item::Part(p) => {
                if p.nested == plan::Nested::Included {
                    continue;
                }
                if let Some(rel) = &p.note {
                    out.push((rel.clone(), false));
                    counts.push(number.clone());
                }
                if let Some(number) = number {
                    walk(&p.items, &number, out, counts);
                }
            }
        }
    }
}

/// The items of a level with the number the export prints them with; a chapter left out and a book of its own that is left out have none and are not listed.
fn numbered<'a>(items: &'a [plan::Item], prefix: &str) -> Vec<(&'a plan::Item, Option<String>)> {
    let (mut n, mut appendices) = (0, 0);
    let next = |n: &mut usize| {
        *n += 1;
        if prefix.is_empty() {
            n.to_string()
        } else {
            format!("{prefix}.{n}")
        }
    };
    let mut out = Vec::new();
    for item in items {
        let number = match item {
            plan::Item::Chapter(c) if c.left_out => continue,
            plan::Item::Part(p) if p.nested == plan::Nested::LeftOut => continue,
            plan::Item::Chapter(c) => match c.part {
                Role::Front => None,
                Role::Appendix => {
                    appendices += 1;
                    Some(crate::markdown::labels::letter(appendices))
                }
                _ => Some(next(&mut n)),
            },
            plan::Item::Part(_) => Some(next(&mut n)),
        };
        out.push((item, number));
    }
    out
}

/// The book of its own that the export prints as a part and that holds `rel` (BOOK-026, #773): its folder note is its top, its
/// notes are numbered inside the enclosing book's part, as the export numbers them. The innermost such book wins. `None` when `rel`
/// is in no such book.
fn nested_of(items: &[plan::Item], prefix: &str, rel: &Path) -> Option<Book> {
    for (item, number) in numbered(items, prefix) {
        let (plan::Item::Part(p), Some(number)) = (item, number) else { continue };
        if let Some(inner) = nested_of(&p.items, &number, rel) {
            return Some(inner);
        }
        if p.nested != plan::Nested::Included {
            continue;
        }
        let (mut notes, mut counts) = (Vec::new(), Vec::new());
        if let Some(note) = &p.note {
            notes.push((note.clone(), false));
            counts.push(Some(number.clone()));
        }
        walk(&p.items, &number, &mut notes, &mut counts);
        if notes.iter().any(|(n, _)| n == rel) {
            let top = p.folder_note.clone()?;
            return Some(Book { dir: top.parent().map(Path::to_path_buf).unwrap_or_default(), top, notes, counts });
        }
    }
    None
}

/// The citations of the open note as the style formats them, and the entries cited in the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Formatted {
    /// the bytes of each group of the open note and its text; a group with no key of the bibliography is not in the list
    pub groups: Vec<(Range<usize>, String)>,
    /// the entries cited in the document, in the order of the style
    pub references: Vec<Reference>,
}

/// What the editor and the reading view need to know about the document of the open note.
#[derive(Clone, Debug)]
pub struct View {
    /// the book, with the open note at `index` of its notes
    pub book: Option<Arc<Book>>,
    pub index: usize,
    pub labels: Labels,
    pub lang: Lang,
    pub captions: Captions,
    /// the bibliography in effect
    pub bib: Effect,
    /// the abbreviations and the glossary of the document (ADR-0039 §8)
    pub glossary: Arc<Glossary>,
    /// Set when the view was built for the reading view: the citations formatted.
    pub formatted: Option<Formatted>,
}

impl Default for View {
    fn default() -> Self {
        View { book: None, index: 0, labels: labels::of_note(""), lang: Lang::En, captions: Captions::of(""), bib: Effect::default(), glossary: Arc::default(), formatted: None }
    }
}

#[cfg(test)]
thread_local! {
    /// how many views this thread built (tests, PERF-034)
    pub(crate) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl View {
    /// The view of a note, or of the book it is a note of: `texts` are the texts of its notes in
    /// reading order (the one note when it stands alone) and `index` the open one; `top` is the text
    /// of the top folder note (the open note itself when it stands alone). `format` asks for the
    /// citations to be formatted too (the reading view).
    pub fn build(book: Option<Arc<Book>>, texts: &[&str], index: usize, top: &str, bib: Effect, format: bool) -> View {
        View::build_styled(book, texts, index, top, bib, format, None)
    }

    /// [`View::build`] with a citation style that takes the place of the property `citation-style:`
    /// (the export dialog, ADR-0039 §5).
    pub fn build_styled(book: Option<Arc<Book>>, texts: &[&str], index: usize, top: &str, bib: Effect, format: bool, style: Option<Style>) -> View {
        #[cfg(test)]
        BUILT.with(|b| b.set(b.get() + 1));
        let labels = match &book {
            Some(b) => {
                // a chapter's title for BOOK-006's rule that a first `# Title` says it
                let titles: Vec<String> = b
                    .notes
                    .iter()
                    .zip(texts)
                    .map(|((rel, _), text)| plan::property(text, "title").unwrap_or_else(|| crate::vault::title_of(&rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string()))
                    .collect();
                let sources: Vec<Source> = texts
                    .iter()
                    .zip(&b.notes)
                    .zip(&titles)
                    .enumerate()
                    .map(|(n, ((text, (_, chapter)), title))| Source {
                        text,
                        role: if *chapter { Role::of_note(text) } else { Role::Other },
                        title: Some(title.as_str()),
                        number: b.counts.get(n).and_then(|c| c.as_deref()).filter(|_| *chapter),
                    })
                    .collect();
                labels::of_book(&sources, Some(top))
            }
            None => labels::of_note(texts.first().copied().unwrap_or("")),
        };
        let lang = Lang::property(top).unwrap_or_default();
        let style = style.or_else(|| Style::property(top)).unwrap_or_default();
        let formatted = format.then(|| format_document(texts, index, &bib, style, lang));
        View { book, index, labels, lang, captions: Captions::of(top), bib, glossary: Arc::new(Glossary::of_texts(texts)), formatted }
    }

    /// The views of all the notes of a book as the exports lay it out (BOOK-020, BOOK-021): one
    /// per source, in reading order, with the same numbers (per chapter, or continuous as the top
    /// folder note says), the same bibliography and the citations formatted over the whole book, so
    /// that a numeric style numbers by the first citation in the book and every note lists the same
    /// entries. `top` is the text of the top folder note; `style` takes the place of its
    /// `citation-style:` (the export dialog).
    pub fn of_book(book: Arc<Book>, sources: &[Source], top: &str, bib: Effect, style: Option<Style>) -> Vec<View> {
        let labels = labels::of_book(sources, Some(top));
        let lang = Lang::property(top).unwrap_or_default();
        let style = style.or_else(|| Style::property(top)).unwrap_or_default();
        let texts: Vec<&str> = sources.iter().map(|s| s.text).collect();
        let (groups, references) = format_all(&texts, &bib, style, lang);
        let glossary = Arc::new(Glossary::of_texts(&texts));
        groups
            .into_iter()
            .enumerate()
            .map(|(index, groups)| View {
                book: Some(book.clone()),
                index,
                labels: labels.clone(),
                lang,
                captions: Captions::of(top),
                bib: bib.clone(),
                glossary: glossary.clone(),
                formatted: Some(Formatted { groups, references: references.clone() }),
            })
            .collect()
    }

    /// Whether a bibliography is in effect.
    pub fn has_bibliography(&self) -> bool {
        self.bib.in_effect()
    }

    /// The text of a reference group `[@fig:a; @fig:b]`; `None` while one of its labels does not exist.
    pub fn reference_text(&self, group: &Group) -> Option<String> {
        let mut items = Vec::new();
        for item in &group.items {
            let Target::Reference { kind, id } = &item.target else { continue };
            if !kind.is_labelled() {
                return None;
            }
            items.push((self.labels.get(*kind, id)?, item.suppress_author));
        }
        (!items.is_empty()).then(|| super::group(&items, self.lang))
    }
}

/// What stands for a span of the note text in a document that is not edited (the reading view,
/// the built-in PDF, the site): the thesis syntax of ADR-0039 §1 to §4, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// `{#fig:x}`: it is no text
    Label,
    /// a citation group: the text the style gives it, the entries it cites as the style writes them (one to a line) and their keys
    Citation { text: String, tip: String, keys: Vec<String> },
    /// a reference group: the word and number, the captions it names and the labels
    Reference { text: String, tip: String, targets: Vec<(Kind, String)> },
    /// an abbreviation or a term of the glossary (`@abbr:ml`, `@gls:entropy`): the long form with the
    /// short one at the first use of an abbreviation, else the short form or the name; the tip is the long form or the description
    Term { text: String, tip: String },
    /// a group that does not resolve stays as written; the tip says why
    Broken { tip: String },
}

/// A span of the note text and what stands for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub shown: Shown,
}

/// The lists a document prints where a marker line (`<!-- shale: bibliography -->`) stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bibliography,
    ListOfFigures,
    ListOfTables,
    ListOfAbbreviations,
    ListOfGlossary,
}

impl Marker {
    /// The marker a trimmed line is, if it is one.
    pub fn of(trimmed: &str) -> Option<Marker> {
        let inner = trimmed.strip_prefix("<!--")?.strip_suffix("-->")?;
        match inner.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["shale:", "bibliography"] => Some(Marker::Bibliography),
            ["shale:", "list-of-figures"] => Some(Marker::ListOfFigures),
            ["shale:", "list-of-tables"] => Some(Marker::ListOfTables),
            ["shale:", "list-of-abbreviations"] => Some(Marker::ListOfAbbreviations),
            ["shale:", "list-of-glossary"] => Some(Marker::ListOfGlossary),
            _ => None,
        }
    }
}

/// A list the document prints at `line` (the marker's line; the number of lines for the end of the note).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub line: usize,
    pub what: Marker,
}

impl View {
    /// The spans of the citations, references and labels of `text` (the open note) with what stands
    /// for each, in the order of the text. A group that has nothing to show (a citation without a
    /// bibliography) is no span.
    pub fn spans(&self, text: &str) -> Vec<Span> {
        let has = |k: &str| self.bib.has_key(k);
        let formatted = self.formatted.as_ref();
        let mut out = Vec::new();
        for token in citations::scan(text, self.bib.in_effect().then_some(&has as &dyn Fn(&str) -> bool)) {
            match token {
                Token::Label(l) => out.push(Span { range: l.range, shown: Shown::Label }),
                Token::Group(g) => {
                    let range = g.range.clone();
                    if g.items.iter().any(|i| matches!(i.target, Target::Citation(_))) {
                        if let Some(shown) = formatted.and_then(|f| f.groups.iter().find(|(r, _)| *r == range)).map(|(_, t)| t.clone()) {
                            let keys = g.items.iter().filter_map(|i| if let Target::Citation(k) = &i.target { Some(k.clone()) } else { None }).collect();
                            out.push(Span { range, shown: Shown::Citation { text: shown, tip: self.entries_of(&g), keys } });
                        } else if let Some(Target::Citation(key)) = g.items.iter().find(|i| i.known == Some(false)).map(|i| &i.target) {
                            out.push(Span { range, shown: Shown::Broken { tip: format!("“{key}” is not in the bibliography") } });
                        }
                    } else if g.items.iter().any(|i| matches!(&i.target, Target::Reference { kind, .. } if kind.is_labelled())) {
                        match self.reference_text(&g) {
                            Some(shown) => {
                                let targets = g.items.iter().filter_map(|i| if let Target::Reference { kind, id } = &i.target { Some((*kind, id.clone())) } else { None }).collect();
                                out.push(Span { range, shown: Shown::Reference { text: shown, tip: self.captions_of(&g), targets } });
                            }
                            None => {
                                let missing = g.items.iter().find_map(|i| match &i.target {
                                    Target::Reference { kind, id } if kind.is_labelled() && self.labels.get(*kind, id).is_none() => Some(format!("There is no label {{#{}:{id}}} in the document", kind.prefix())),
                                    _ => None,
                                });
                                out.push(Span { range, shown: Shown::Broken { tip: missing.unwrap_or_default() } });
                            }
                        }
                    } else if g.items.iter().any(|i| matches!(&i.target, Target::Reference { kind, .. } if !kind.is_labelled())) {
                        out.push(Span { range, shown: self.term_group(&g) });
                    }
                }
            }
        }
        out
    }

    /// What a group of `@abbr:key` and `@gls:key` is: the words of its items, or a broken group
    /// when an item names a key no block defines (ADR-0039 §8).
    pub(crate) fn term_group(&self, g: &Group) -> Shown {
        let (mut shown, mut tips) = (Vec::new(), Vec::new());
        for item in &g.items {
            let Target::Reference { kind, id } = &item.target else { continue };
            match self.glossary.written(*kind, id, item.suppress_author, self.index, item.range.start) {
                Some((text, tip)) => {
                    shown.push(text);
                    tips.push(tip);
                }
                None => return Shown::Broken { tip: format!("There is no entry {}:{id} in the abbreviations and glossary blocks", kind.prefix()) },
            }
        }
        Shown::Term { text: shown.join(", "), tip: tips.join("\n") }
    }

    /// The entries a citation group cites, as the style writes them, one to a line.
    fn entries_of(&self, g: &Group) -> String {
        let Some(f) = &self.formatted else { return String::new() };
        g.items
            .iter()
            .filter_map(|i| match &i.target {
                Target::Citation(key) => f.references.iter().find(|r| r.key == *key).map(|r| format!("{}{}", r.label.as_deref().map(|l| format!("{l} ")).unwrap_or_default(), r.text)),
                Target::Reference { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The captions of the labels a group of references names, one to a line.
    fn captions_of(&self, g: &Group) -> String {
        g.items
            .iter()
            .filter_map(|i| match &i.target {
                Target::Reference { kind, id } => self.labels.get(*kind, id).filter(|e| !e.caption.is_empty()).map(|e| e.caption.clone()),
                Target::Citation(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The label of `kind` that ends the line `line` of the open note (a figure's embed has it after
    /// it, a table's caption line has it), if the document has it.
    pub fn label_on(&self, kind: Kind, line: usize) -> Option<&Entry> {
        self.labels.entries.iter().find(|e| e.kind == kind && e.source == self.index && e.line == line)
    }

    /// The number of the display equation on `lines`, in brackets, as it stands at the right margin.
    pub fn equation_number(&self, lines: &Range<usize>) -> Option<String> {
        self.labels.entries.iter().find(|e| e.kind == Kind::Equation && e.source == self.index && lines.contains(&e.line)).and_then(|e| e.number.as_ref()).map(|n| format!("({n})"))
    }

    /// The line of text a figure's or table's caption is: "Figure 3: Results of run 2".
    pub fn caption_text(&self, entry: &Entry) -> String {
        let label = super::caption_label(entry, self.lang);
        if entry.caption.is_empty() {
            label
        } else {
            format!("{label}: {}", entry.caption)
        }
    }

    /// Whether the captions of `kind` (figures or tables) stand above (the properties `figure-caption:` and `table-caption:`).
    pub fn caption_above(&self, kind: Kind) -> bool {
        (if kind == Kind::Table { self.captions.table } else { self.captions.figure }) == CaptionAt::Above
    }

    /// The labelled figures or tables of the open note, in the order of the text.
    pub fn floats(&self, kind: Kind) -> Vec<&Entry> {
        self.labels.entries.iter().filter(|e| e.kind == kind && e.source == self.index).collect()
    }

    /// In a book, the number each heading of the open note is printed with in the exports, by line
    /// (BOOK-025); none for a note that stands alone.
    pub fn heading_numbers(&self) -> Option<&std::collections::HashMap<usize, String>> {
        self.book.as_ref().and_then(|_| self.labels.headings.get(self.index))
    }

    /// The floats a list of figures or tables prints: those of the open note, and in a book those of
    /// all its notes in the reading order (BOOK-024).
    pub fn list_floats(&self, kind: Kind) -> Vec<&Entry> {
        if self.book.is_some() {
            self.labels.entries.iter().filter(|e| e.kind == kind).collect()
        } else {
            self.floats(kind)
        }
    }

    /// The entries cited in the document, as the style writes them; empty when none is.
    pub fn references(&self) -> &[Reference] {
        self.formatted.as_ref().map_or(&[], |f| &f.references)
    }

    /// Where the document prints its lists: the bibliography (at its marker, else at the end of
    /// `text`, given as the number of its lines), the list of figures and the list of tables (at
    /// their markers). A list with nothing in it is left out. In a book every list is the book's and is
    /// printed where a note has its marker (BOOK-021, BOOK-024).
    pub fn blocks(&self, text: &str) -> Vec<Block> {
        let in_book = self.book.is_some();
        let lines = crate::markdown::lines_with_offsets(text);
        let fenced = crate::markdown::fenced_code_lines(text);
        let front = crate::markdown::front_matter_lines(text);
        let has = |m: Marker| match m {
            Marker::Bibliography => !self.references().is_empty(),
            Marker::ListOfFigures => !self.list_floats(Kind::Figure).is_empty(),
            Marker::ListOfTables => !self.list_floats(Kind::Table).is_empty(),
            Marker::ListOfAbbreviations => !self.glossary.list(Kind::Abbreviation).is_empty(),
            Marker::ListOfGlossary => !self.glossary.list(Kind::Glossary).is_empty(),
        };
        let marked = |n: usize, l: &str| Marker::of(l.trim()).filter(|_| n >= front && !fenced.get(n).copied().unwrap_or(false));
        let mut out: Vec<Block> = lines.iter().enumerate().filter_map(|(n, (_, l))| marked(n, l).filter(|m| has(*m)).map(|what| Block { line: n, what })).collect();
        if !in_book && has(Marker::Bibliography) && !lines.iter().enumerate().any(|(n, (_, l))| marked(n, l) == Some(Marker::Bibliography)) {
            out.push(Block { line: lines.len(), what: Marker::Bibliography });
        }
        out
    }

    /// What an export of the note has to say about its thesis syntax: a label used twice, a
    /// reference to a label nobody has, a key the bibliography lacks, citations without a bibliography.
    pub fn warnings(&self, text: &str) -> Vec<String> {
        let mut out: Vec<String> = self.bib.messages.clone();
        out.extend(self.labels.duplicates.iter().filter(|d| d.source == self.index).map(|d| format!("The label {{#{}:{}}} is used twice; the first one counts", d.kind.prefix(), d.id)));
        out.extend(self.labels.unresolved.iter().filter(|u| u.source == self.index).map(|u| format!("There is no label {{#{0}:{1}}} for the reference @{0}:{1}", u.kind.prefix(), u.id)));
        let has = |k: &str| self.bib.has_key(k);
        let mut cited = false;
        for token in citations::scan(text, self.bib.in_effect().then_some(&has as &dyn Fn(&str) -> bool)) {
            let Token::Group(g) = token else { continue };
            for item in &g.items {
                match &item.target {
                    Target::Citation(key) => {
                        cited = true;
                        if item.known == Some(false) {
                            out.push(format!("The key “{key}” is not in the bibliography"));
                        }
                    }
                    Target::Reference { kind, id } if !kind.is_labelled() && self.glossary.get(*kind, id).is_none() => {
                        out.push(format!("There is no entry {}:{id} in the abbreviations and glossary blocks: it stays text", kind.prefix()));
                    }
                    Target::Reference { .. } => {}
                }
            }
        }
        if cited && !self.has_bibliography() {
            out.push("The note has citations and no bibliography is in effect (bibliography: or the vault's setting), so they are printed as written".to_string());
        }
        out.extend(citations::malformed_labels(text).iter().map(|m| m.warning(text, None)));
        out
    }
}

/// Format the citations of a document: all the groups of the notes in reading order go through the
/// style at once, so that numbers follow the first citation in the document; those of `index` are returned.
fn format_document(texts: &[&str], index: usize, bib: &Effect, style: Style, lang: Lang) -> Formatted {
    let (mut groups, references) = format_all(texts, bib, style, lang);
    let groups = if index < groups.len() { groups.swap_remove(index) } else { Vec::new() };
    Formatted { groups, references }
}

/// The bytes of a citation group and its text.
type Cited = (Range<usize>, String);

/// The citations of every note of a document as the style formats them (the bytes of each group
/// and its text, a note at a time), and the entries cited in the document.
fn format_all(texts: &[&str], bib: &Effect, style: Style, lang: Lang) -> (Vec<Vec<Cited>>, Vec<Reference>) {
    let has = |k: &str| bib.has_key(k);
    let all: Vec<Vec<Group>> = texts
        .iter()
        .map(|t| {
            citations::scan(t, bib.in_effect().then_some(&has as &dyn Fn(&str) -> bool))
                .into_iter()
                .filter_map(|tok| match tok {
                    Token::Group(g) if g.items.iter().any(|i| matches!(i.target, Target::Citation(_)) && i.known == Some(true)) => Some(g),
                    _ => None,
                })
                .collect()
        })
        .collect();
    let groups: Vec<&Group> = all.iter().flatten().collect();
    let entry = |k: &str| bib.entry(k).and_then(|e| e.csl.clone());
    let rendered = format::render(&groups, &entry, style, lang);
    let mut next = 0;
    let per_note = all
        .iter()
        .map(|mine| {
            mine.iter()
                .filter_map(|g| {
                    next += 1;
                    rendered.citations.get(next - 1).cloned().flatten().map(|t| (g.range.clone(), t))
                })
                .collect()
        })
        .collect();
    (per_note, rendered.references)
}

/// The bibliography in effect that a `.bib` text gives, for the tests of the editor and the reading view.
#[cfg(test)]
pub(crate) fn test_effect(bib: &str) -> Effect {
    let mut parsed = crate::bibliography::reader::parse(bib);
    parsed.entries.sort_by(|a, b| a.key.cmp(&b.key));
    let index = crate::bibliography::reader::FileIndex { entries: parsed.entries, skipped: 0, modified: None };
    Effect { files: vec![(PathBuf::from("refs.bib"), Arc::new(index))], ..Effect::default() }
}

#[cfg(test)]
mod tests {
    use super::test_effect as effect_with;
    use super::*;

    const BIB: &str = "@book{a, author = {Meier, Anna}, title = {Alpha}, date = {2020}, publisher = {P}}\n@book{b, author = {Schulz, Bo}, title = {Beta}, date = {2021}, publisher = {Q}}\n";

    // spec: EDIT-127
    #[test]
    fn edit_127_a_view_of_a_note_numbers_its_labels_and_formats_its_citations_in_its_language() {
        let text = "---\nlanguage: de\ncitation-style: apa\n---\nAls [@a, S. 3] und @b zeigen.\n\n![[x.png|Plot]]{#fig:p}\n\nSiehe @fig:p.\n";
        let v = View::build(None, &[text], 0, text, effect_with(BIB), true);
        assert_eq!(v.lang, Lang::De);
        let f = v.formatted.expect("formatted");
        let shown: Vec<&str> = f.groups.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(shown, ["(Meier, 2020, S. 3)", "Schulz (2021)"]);
        assert_eq!(f.references.len(), 2);
        assert_eq!(&text[f.groups[0].0.clone()], "[@a, S. 3]");
        assert_eq!(v.labels.entries.len(), 1);
    }

    // spec: EDIT-127
    #[test]
    fn edit_127_a_reference_group_is_its_word_and_number_and_unknown_when_a_label_is_missing() {
        let text = "![[x.png|A]]{#fig:a}\n\n![[y.png|B]]{#fig:b}\n\n[@fig:a; @fig:b] and [-@fig:b] and @fig:zz\n";
        let v = View::build(None, &[text], 0, text, Effect::default(), false);
        let groups: Vec<Group> = citations::scan(text, None).into_iter().filter_map(|t| if let Token::Group(g) = t { Some(g) } else { None }).collect();
        assert_eq!(v.reference_text(&groups[0]).as_deref(), Some("Figures 1 and 2"));
        assert_eq!(v.reference_text(&groups[1]).as_deref(), Some("2"));
        assert_eq!(v.reference_text(&groups[2]), None);
    }

    // spec: EDIT-127
    #[test]
    fn edit_127_a_book_formats_by_the_first_citation_in_the_whole_book() {
        let book = Arc::new(Book { dir: PathBuf::from("T"), top: PathBuf::from("T/T.md"), notes: vec![(PathBuf::from("T/one.md"), true), (PathBuf::from("T/two.md"), true)], counts: vec![] });
        let (one, two) = ("# One\n\nSee [@b].\n", "# Two\n\nSee [@a] and [@b].\n");
        let top = "---\ncitation-style: numeric\n---\n";
        let v = View::build(Some(book), &[one, two], 1, top, effect_with(BIB), true);
        let f = v.formatted.expect("formatted");
        assert_eq!(f.groups.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["[2]", "[1]"], "b was cited first, in chapter one");
        assert_eq!(f.references.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }

    // spec: BOOK-021
    #[test]
    fn book_021_every_note_of_a_book_has_the_formatted_citations_of_the_whole_book_and_the_same_references() {
        let book = Arc::new(Book { dir: PathBuf::from("T"), top: PathBuf::from("T/T.md"), notes: vec![(PathBuf::from("T/one.md"), true), (PathBuf::from("T/two.md"), true)], counts: vec![] });
        let (one, two) = ("# One\n\nSee [@b].\n", "# Two\n\nSee [@a] and [@b].\n");
        let top = "---\ncitation-style: numeric\n---\n";
        let sources = [Source { text: one, role: Role::Chapter, title: Some("One"), number: None }, Source { text: two, role: Role::Chapter, title: Some("Two"), number: None }];
        let views = View::of_book(book, &sources, top, effect_with(BIB), None);
        let shown = |v: &View| v.formatted.as_ref().unwrap().groups.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>();
        assert_eq!(shown(&views[0]), ["[1]"]);
        assert_eq!(shown(&views[1]), ["[2]", "[1]"]);
        let keys = |v: &View| v.references().iter().map(|r| r.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&views[0]), ["b", "a"]);
        assert_eq!(keys(&views[0]), keys(&views[1]));
        assert_eq!(views[1].index, 1);
    }

    // spec: BOOK-025
    #[test]
    fn book_025_the_headings_of_a_chapter_are_numbered_as_the_export_prints_them() {
        let book = Arc::new(Book { dir: PathBuf::from("T"), top: PathBuf::from("T/T.md"), notes: vec![(PathBuf::from("T/one.md"), true), (PathBuf::from("T/two.md"), true)], counts: vec![Some("1".into()), Some("2.1".into())] });
        let (one, two) = ("# One\n", "# Two\n\n## Setup\n### Deep\n## Next\n");
        let view = |index| View::build(Some(book.clone()), &[one, two], index, "", Effect::default(), false);
        // the title line is the chapter, the headings go below its number, as the contents of the PDF print them
        let numbers = |v: &View| v.heading_numbers().unwrap().iter().map(|(l, n)| (*l, n.clone())).collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(numbers(&view(1)).into_iter().collect::<Vec<_>>(), [(0, "2.1".to_string()), (2, "2.1.1".to_string()), (3, "2.1.1.1".to_string()), (4, "2.1.2".to_string())]);
        assert_eq!(numbers(&view(0)).get(&0).map(String::as_str), Some("1"));
        // a note that stands alone has none of the book's, and one that is no chapter has no number
        assert!(View::build(None, &[two], 0, two, Effect::default(), false).heading_numbers().is_none());
        let intro = Arc::new(Book { notes: vec![(PathBuf::from("T/T.md"), false)], counts: vec![None], ..(*book).clone() });
        assert!(View::build(Some(intro), &[two], 0, two, Effect::default(), false).heading_numbers().unwrap().is_empty());
    }

    // spec: BOOK-026, BOOK-025
    #[test]
    fn book_026_the_notes_of_a_book_of_its_own_are_numbered_on_the_screen_as_the_enclosing_export_prints_them_when_it_includes_it() {
        let top = |include: &str| format!("---\ntitle: The Guide\norder: [Intro, Thesis, Zebra]\nbibliography: outer.bib\n{include}---\nGuide words.\n");
        let files = [
            ("Guide/Intro.md", "# Intro\n"),
            ("Guide/Zebra.md", "# Zebra\n"),
            ("Guide/outer.bib", BIB),
            ("Guide/Thesis/Thesis.md", "---\ntitle: The Thesis\nbibliography: refs.bib\n---\nThesis words.\n"),
            ("Guide/Thesis/Abstract.md", "---\nthesis-part: abstract\n---\nAbstract text.\n"),
            ("Guide/Thesis/Chapter.md", "# Chapter\n\n## Setup\n"),
            ("Guide/Thesis/Extra.md", "---\nthesis-part: appendix\n---\n# Extra\n"),
            ("Guide/Thesis/refs.bib", BIB),
        ];
        let dir = test_dir::TestDir::with_name("view-nested-numbers", "vault");
        for (name, text) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let of = |include: &str, note: &str| {
            std::fs::write(dir.join("Guide/index.md"), top(include)).unwrap();
            let vault = Vault::open(&dir).unwrap();
            let text = |p: &Path| vault.notes.get(p).map(|n| n.text.clone()).unwrap_or_default();
            Book::of(&vault, Path::new(note), &text)
        };
        let counts = |b: &Book| b.notes.iter().zip(&b.counts).map(|((rel, _), c)| (rel.file_stem().unwrap().to_string_lossy().into_owned(), c.clone())).collect::<Vec<_>>();
        let some = |s: &str| Some(s.to_string());
        // left out (the default): the thesis is a book of its own, numbered from 1, and the guide's book has none of its notes
        let alone = of("", "Guide/Thesis/Chapter.md").expect("the thesis is a book");
        assert_eq!((alone.top.clone(), counts(&alone)[0].clone()), (PathBuf::from("Guide/Thesis/Thesis.md"), ("Thesis".to_string(), None)), "{:?}", counts(&alone));
        assert!(counts(&alone).contains(&("Chapter".into(), some("1"))), "{:?}", counts(&alone));
        let guide = of("", "Guide/Intro.md").unwrap();
        assert_eq!(counts(&guide), [("index".to_string(), None), ("Intro".to_string(), some("1")), ("Zebra".to_string(), some("2"))]);
        // included: the part is number 2 of the guide, its chapter 2.1, its appendix A, its front matter has none, as the PDF prints them
        let nested = of("print-include-books: true\n", "Guide/Thesis/Chapter.md").expect("the part is a book of its own");
        assert_eq!(nested.top, PathBuf::from("Guide/Thesis/Thesis.md"));
        assert_eq!(counts(&nested), [("Thesis".to_string(), some("2")), ("Abstract".to_string(), None), ("Chapter".to_string(), some("2.1")), ("Extra".to_string(), some("A"))]);
        // the guide's own notes are numbered around it, and the part's notes are no notes of the guide's book
        let guide = of("print-include-books: true\n", "Guide/Zebra.md").unwrap();
        assert_eq!(counts(&guide), [("index".to_string(), None), ("Intro".to_string(), some("1")), ("Zebra".to_string(), some("3"))]);
        // the headings of the chapter are numbered as the export prints them
        let chapter = "# Chapter\n\n## Setup\n";
        let book = Arc::new(nested);
        let texts = ["Thesis words.\n", "Abstract text.\n", chapter, "# Extra\n"];
        let view = View::build(Some(book), &texts, 2, "", Effect::default(), false);
        let numbers: std::collections::BTreeMap<usize, String> = view.heading_numbers().unwrap().iter().map(|(l, n)| (*l, n.clone())).collect();
        assert_eq!(numbers.into_values().collect::<Vec<_>>(), ["2.1", "2.1.1"]);
    }

    // spec: EDIT-127
    #[test]
    fn edit_127_the_captions_stand_where_the_properties_say_and_tables_above_figures_below_by_default() {
        assert_eq!(Captions::of(""), Captions { figure: CaptionAt::Below, table: CaptionAt::Above });
        assert_eq!(Captions::of("---\nfigure-caption: above\ntable-caption: below\n---\n"), Captions { figure: CaptionAt::Above, table: CaptionAt::Below });
    }

    // spec: EDIT-192
    #[test]
    fn edit_192_the_warnings_of_a_note_name_a_malformed_label() {
        let text = "![[a.png]]{#fig: A caption}\n";
        let v = View::build(None, &[text], 0, text, Effect::default(), false);
        let w = v.warnings(text);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("{#fig: A caption} is no label (") && w[0].ends_with("it is printed as written"), "{w:?}");
        assert!(View::build(None, &[""], 0, "", Effect::default(), false).warnings("").is_empty());
    }

    // spec: PDF-041
    #[test]
    fn pdf_041_a_view_shows_a_use_as_the_term_and_a_use_without_a_block_as_broken_and_lists_the_markers() {
        let text = "```abbreviations\nml: ML | Machine Learning\n```\n\n@abbr:ml and [-@abbr:ml] and @abbr:zz\n\n<!-- shale: list-of-abbreviations -->\n\n<!-- shale: list-of-glossary -->\n";
        let v = View::build(None, &[text], 0, text, Effect::default(), false);
        let spans = v.spans(text);
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].shown, Shown::Term { text: "Machine Learning (ML)".into(), tip: "Machine Learning".into() });
        assert_eq!(spans[1].shown, Shown::Term { text: "ML".into(), tip: "Machine Learning".into() });
        assert!(matches!(&spans[2].shown, Shown::Broken { tip } if tip.contains("abbr:zz")), "{:?}", spans[2]);
        // only the list that has entries is printed
        let blocks = v.blocks(text);
        assert_eq!(blocks.iter().map(|b| b.what).collect::<Vec<_>>(), [Marker::ListOfAbbreviations]);
        assert_eq!(Marker::of("<!-- shale: list-of-glossary -->"), Some(Marker::ListOfGlossary));
        let w = v.warnings(text);
        assert!(w.iter().any(|w| w.contains("abbr:zz")), "{w:?}");
    }
}
