//! A folder as one book through Typst (TYP-005, ADR-0053, #815): the plan of `pdf::book` (parts, chapters, nested books, front
//! matter and appendix, BOOK-001 to BOOK-026) written as one Typst document of a template, with the notes through the same writer
//! as a single note (`writer.rs`). What the LaTeX book (`pdf/tex/book.rs`) does with `\part`, `\chapter`, `\frontmatter`, `\appendix`
//! and a `refsection` is here a heading level, a numbering and a page numbering set for the part of the document that has it.

use super::compile::{self, Compiled, Files, Item as FileItem, Job};
use super::fonts::{self, FontFile};
use super::packages;
use super::template::{self, Kind};
use super::writer::{self, BookLinks, Options, Writer};
use crate::fonts::resolve::Values;
use crate::markdown::labels::{self, Role as Part};
use crate::markdown::{self, citations};
use crate::pdf::blocks::{self, Block, Marker};
use crate::pdf::book::{self, Item, Nested, Plan};
use crate::pdf::book_export::Progress;
use crate::pdf::export::ExportOptions;
use crate::pdf::export_fonts::Made;
use crate::thesis::glossary::Glossary;
use crate::thesis::Lang;
use crate::vault::{FileKind, Vault};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// Why Slides cannot hold a folder (TYP-005).
use crate::pdf::export_dialog::TYPST_SLIDES_ONE_NOTE;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// the top folder's note: text before the first chapter, no heading of its own
    Intro,
    Part,
    Chapter,
}

/// A part, a chapter or the intro, in reading order, as it is written.
struct Section {
    role: Role,
    /// front matter, an appendix chapter or a chapter (`thesis-part:`)
    part: Part,
    /// the depth of its own heading in the plan, from 0; the headings of its note go below it
    rank: usize,
    title: String,
    rel: Option<PathBuf>,
    text: String,
    /// the note's blocks, the heading that says the title again left out (PDF-008)
    blocks: Vec<Block>,
    /// the id of the label `{#sec:id}` that the heading left out carried (BOOK-020)
    title_label: Option<String>,
    /// the book of its own the section is in (BOOK-026): 0 is the exported book
    seg: usize,
}

/// What the walk down the plan keeps.
struct Walk<'v> {
    vault: &'v Vault,
    /// a thesis: a note directly in the folder is a chapter below the parts; an article has no such rank
    book: bool,
    web_images: bool,
    /// the `file://` addresses of the pictures the walk fetched: the only ones read from outside the vault (SEC-087)
    web_files: Vec<String>,
    warnings: Vec<String>,
    out: Vec<Section>,
    seg: usize,
    /// the folder notes of the books of their own met, by their number minus one
    books: Vec<Option<PathBuf>>,
}

impl Walk<'_> {
    fn chapter_at(&self, depth: usize) -> usize {
        if self.book {
            depth.max(1)
        } else {
            depth
        }
    }

    fn push(&mut self, role: Role, rank: usize, title: String, rel: Option<PathBuf>) {
        // a drawing (a card of a board) has no text: its chapter is the drawing, embedded
        let drawing = rel.as_deref().filter(|r| self.vault.file(r).is_some_and(|f| f.kind == FileKind::Drawing));
        let text = match (drawing, rel.as_deref().and_then(|r| self.vault.notes.get(r).map(|n| (r, &n.text)))) {
            (Some(r), _) => format!("![[{}]]", r.to_string_lossy()),
            // the embedded notes, the images from the web and the comments are read as every export reads them (LINK-019, EDIT-186, EDIT-154)
            (None, Some((r, text))) => {
                let embedded = markdown::export_embeds::expand(self.vault, r, text, crate::markdown::export_scope::Scope::All);
                let web = crate::web_images::for_export(&embedded, self.web_images, None);
                self.web_files.extend(web.files);
                for w in web.warnings {
                    if !self.warnings.contains(&w) {
                        self.warnings.push(w);
                    }
                }
                let prepared = markdown::export_prep::prepare_for_export(&web.text);
                // a raw HTML tag with an address is not printed as characters (PDF-051, #1504)
                let text = labels::strip_heading_classes(&markdown::export_prep::raw_html_out(&prepared, &r.to_string_lossy(), text)).0;
                self.warnings.extend(markdown::export_prep::notices(&r.to_string_lossy()));
                self.warnings.extend(markdown::export_prep::take_footnote_notices());
                text
            }
            (None, None) => String::new(),
        };
        // text that looks like a label and is none: a warning naming the note, as the other exports say it (EDIT-192, #876)
        self.warnings.extend(markdown::citations::malformed_labels(&text).iter().map(|m| m.warning(&text, Some(&title))));
        let mut blocks = blocks::parse_anchored(&text, &Default::default());
        let title_label = if role == Role::Intro { None } else { drop_title_heading(&mut blocks, &title) };
        let part = if role == Role::Chapter { Part::of_note(&text) } else { Part::Other };
        self.out.push(Section { role, part, rank, title, rel, text, blocks, title_label, seg: self.seg });
    }

    fn walk(&mut self, items: &[Item], depth: usize) {
        for item in items {
            match item {
                Item::Chapter(c) if c.left_out => {}
                // a book of its own is left out unless the export includes it as a part (BOOK-026)
                Item::Part(p) if p.nested == Nested::LeftOut => {}
                Item::Chapter(c) => self.push(Role::Chapter, self.chapter_at(depth), c.title.clone(), Some(c.rel.clone())),
                Item::Part(p) => {
                    // a book of its own is a book of its own once: one inside it shares its labels and bibliography
                    let outer = self.seg;
                    if p.nested == Nested::Included && self.seg == 0 {
                        self.books.push(p.folder_note.clone());
                        self.seg = self.books.len();
                    }
                    self.push(Role::Part, depth, p.title.clone(), p.note.clone());
                    self.walk(&p.items, depth + 1);
                    self.seg = outer;
                }
            }
        }
    }
}

/// The label of the heading of section `n` (TYP-013): the `{#sec:id}` of its title line when it had one (BOOK-020, in the namespace of the
/// book of its own it is in), else one of its own.
fn section_label(n: usize, s: &Section) -> String {
    match &s.title_label {
        Some(id) => format!("<{}:{}{id}>", citations::Kind::Section.prefix(), if s.seg > 0 { format!("b{}-", s.seg) } else { String::new() }),
        None => format!("<shale-{}>", n + 1),
    }
}

/// Leave out the first heading when it is a `#` that says the title again (PDF-008); the id of its label, when it has one.
fn drop_title_heading(blocks: &mut Vec<Block>, title: &str) -> Option<String> {
    let first = blocks.iter().position(|b| matches!(b, Block::Heading { .. }))?;
    let Block::Heading { level: 1, text, .. } = &blocks[first] else { return None };
    let (plain, id) = writer::split_label(text, citations::Kind::Section);
    if markdown::heading_plain(&plain).to_lowercase() != markdown::heading_plain(title).to_lowercase() {
        return None;
    }
    blocks.remove(first);
    id
}

/// The numbering of an appendix chapter at the heading level `l` and of what is below it: `A`, `A.1`, `A.1.2`; a heading above it keeps
/// its own numbers (the part of a book of its own).
const APPENDIX_HELPER: &str = "#let shale-appendix(l) = (..n) => { let a = n.pos(); if a.len() < l { numbering(\"1.1\", ..a) } else { numbering(\"A\", a.at(l - 1)) + a.slice(l).fold(\"\", (s, x) => s + \".\" + str(x)) } }\n";

/// The `.bib` text of every book of the export, and the keys it holds. A file that two books share is one; a key that two different
/// files define is an error, because Typst reads one bibliography.
fn bibliography(vault: &Vault, plan: &Plan, secs: &[Section], tops: &[Option<PathBuf>], opts: &ExportOptions, warnings: &mut Vec<String>) -> Result<Option<(String, HashSet<String>)>, String> {
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let mut keys: HashMap<String, usize> = HashMap::new();
    let mut texts = Vec::new();
    for seg in 0..=tops.len() {
        let top = if seg == 0 { plan.note.as_deref() } else { tops[seg - 1].as_deref() };
        let top = top.map(|n| (n, markdown::export_prep::note_text_quiet(vault, n)));
        if !secs.iter().any(|s| s.seg == seg && s.text.contains('@')) {
            continue;
        }
        let (bib, messages) = crate::bibliography::load::load_bib_in(vault, top.as_ref().map(|(n, t)| (*n, &**t)), &opts.thesis.default_bibliography, true, seg);
        warnings.extend(messages);
        for (_, bytes) in bib.iter().flat_map(|b| b.files()) {
            if seen.contains(bytes) {
                continue;
            }
            let text = String::from_utf8_lossy(bytes).into_owned();
            for e in crate::bibliography::reader::parse(&text).entries {
                if let Some(first) = keys.insert(e.key.clone(), texts.len()).filter(|first| *first != texts.len()) {
                    return Err(format!("The key {} is in two bibliographies of the book (the files {} and {}): Typst reads one bibliography, so rename one", e.key, first + 1, texts.len() + 1));
                }
            }
            seen.push(bytes.clone());
            texts.push(text);
        }
    }
    Ok((!texts.is_empty()).then(|| (texts.join("\n"), keys.into_keys().collect())))
}

/// The Typst source of a book and the files it reads (TYP-005).
#[derive(Debug)]
pub(super) struct Written {
    pub source: String,
    pub files: Files,
    pub warnings: Vec<String>,
    /// the files of the fonts the book chose (TYP-008)
    pub font_files: Vec<FontFile>,
}

/// The folder `dir` of the vault as a PDF made by Typst with the template `opts.typst` names (`thesis` or `pub`): the same book as
/// the LaTeX export (TYP-005). `progress` counts the notes written and can stop it.
pub fn export_book(vault: &Vault, dir: &Path, opts: &ExportOptions, progress: Option<&Progress>) -> Result<Made, String> {
    markdown::export_prep::begin();
    let Written { source, files, mut warnings, font_files } = write_book(vault, dir, opts, progress)?;
    // a template of the catalogue needs its packages installed (TYP-011)
    let store = packages::default_store();
    let entry = template::named(opts.typst.unwrap_or("thesis")).and_then(|t| packages::find(t.id));
    if let Some(entry) = entry.filter(|e| !store.installed(e)) {
        return Err(packages::not_installed(entry));
    }
    let job = Job { source, files, fonts: &font_files, packages: entry.map(|e| (&store, e)), cancel: progress.map(|p| &p.cancel), engine: opts.engine.as_ref() };
    let Compiled { pdf, pages, warnings: compiled } = compile::pdf(job).map_err(|errors| format!("Typst could not make the PDF: {}", errors.join("; ")))?;
    tracing::info!(pages, "typst book export");
    warnings.extend(compiled);
    Ok(Made { bytes: pdf, warnings })
}

/// One bibliography: the first marker of the book is where it is printed, a later one has no counterpart and is left out with a
/// warning (the LaTeX book has a `refsection` for every book of its own). Whether the book has a marker.
fn one_bibliography_marker(secs: &mut [Section], warnings: &mut Vec<String>) -> bool {
    let mut marked = false;
    for s in secs {
        s.blocks.retain(|b| {
            if !matches!(b, Block::Marker(Marker::Bibliography)) {
                return true;
            }
            let keep = !marked;
            if !keep {
                warnings.push("A second marker of the bibliography is left out: a Typst book has one bibliography".into());
            }
            marked = true;
            keep
        });
    }
    marked
}

/// The book written as Typst, not yet compiled.
pub(super) fn write_book(vault: &Vault, dir: &Path, opts: &ExportOptions, progress: Option<&Progress>) -> Result<Written, String> {
    let id = opts.typst.unwrap_or("thesis");
    let template = template::named(id).ok_or_else(|| format!("There is no Typst template “{id}”: thesis, pub or beamer"))?;
    if template.kind == Kind::Beamer {
        return Err(TYPST_SLIDES_ONE_NOTE.to_string());
    }
    let stop = || if progress.is_some_and(|p| p.cancel.is_cancelled()) { Err(crate::pdf::export::CANCELLED.to_string()) } else { Ok(()) };
    let plan = book::plan_ordered(vault, dir, opts.include_books, &opts.order)?;
    let mut walk = Walk { vault, book: template.kind == Kind::Thesis, web_images: opts.web_images, web_files: Vec::new(), warnings: Vec::new(), out: Vec::new(), seg: 0, books: Vec::new() };
    if let Some(rel) = &plan.intro {
        walk.push(Role::Intro, walk.chapter_at(0), plan.title.clone(), Some(rel.clone()));
    }
    walk.walk(&plan.items, 0);
    let (mut secs, tops, mut warnings, web_files) = (walk.out, walk.books, walk.warnings, walk.web_files);
    // the notes the book left out because they cannot be read are named, once each (#1488)
    warnings.extend(plan.unreadable_warnings(vault));
    if let Some(p) = progress {
        p.total.store(secs.len(), Ordering::SeqCst);
    }
    let bib = bibliography(vault, &plan, &secs, &tops, opts, &mut warnings)?;
    let marked = one_bibliography_marker(&mut secs, &mut warnings);
    // the front matter of the exported book before the first chapter has roman page numbers, its appendix is lettered
    let has_front = secs.iter().any(|s| s.seg == 0 && s.part == Part::Front);
    let top_text = plan.note.as_deref().map(|n| markdown::export_prep::note_text_quiet(vault, n)).unwrap_or_default();
    let lang = Lang::property(&top_text).unwrap_or_default();
    let mut fm = markdown::front_matter_values(&top_text);
    for (key, value) in [("author", &plan.author), ("date", &plan.date)] {
        if let (false, Some(v)) = (fm.iter().any(|(k, _)| k == key), value) {
            fm.push((key.to_string(), vec![v.clone()]));
        }
    }
    let keys = bib.as_ref().map(|(_, k)| k);
    let wopts = Options { template, bib_file: "refs.bib", bib_keys: keys };
    let mut w = Writer::new(&wopts, lang);
    // the label of every heading of the book: a link `[[Note]]` to a note of the book goes to its chapter (TYP-013)
    let mut labels: HashMap<PathBuf, String> = HashMap::new();
    for (n, s) in secs.iter().enumerate().filter(|(_, s)| s.role != Role::Intro) {
        if let Some(rel) = &s.rel {
            labels.entry(rel.clone()).or_insert_with(|| section_label(n, s));
        }
    }
    w.book_links = Some(BookLinks { vault, from: None, labels });
    // the abbreviations and the glossary of the whole book, one list (TYP-007, ADR-0039 §8)
    w.glossary = Glossary::of_texts(&secs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>());
    // the headings by their rank in the plan: the smallest rank is level 1, a heading of the template that starts a chapter
    let min = secs.iter().filter(|s| s.role != Role::Intro).map(|s| s.rank).min().unwrap_or(0);
    let level_of = |rank: usize| rank.saturating_sub(min) + 1;
    let mut files = Files::new();
    let mut body = String::new();
    let (mut main_started, mut appendix): (bool, Option<usize>) = (!has_front, None);
    let mut appendix_used = false;
    for (n, s) in secs.iter().enumerate() {
        stop()?;
        if appendix.is_some_and(|seg| s.part != Part::Appendix || seg != s.seg) {
            body.push_str("]\n\n");
            appendix = None;
        }
        if n == 0 && has_front {
            body.push_str("#set page(numbering: \"i\")\n#counter(page).update(1)\n\n");
        }
        if s.seg == 0 && !main_started && s.role != Role::Intro && s.part != Part::Front {
            main_started = true;
            body.push_str("#set page(numbering: \"1\")\n#counter(page).update(1)\n\n");
        }
        let level = level_of(s.rank);
        w.ns = if s.seg > 0 { format!("b{}-", s.seg) } else { String::new() };
        w.image_prefix = format!("s{n}/");
        // a footnote in a footnote is written into the outer one (EDIT-318)
        let nested = markdown::footnote_nest::nested_texts(&s.text);
        for m in markdown::footnote_nest::warnings(&s.rel.as_deref().map(crate::vault::rel_to_string).unwrap_or_default(), &nested.left) {
            w.warn(m);
        }
        w.notes = nested.texts;
        w.base = level;
        if let Some(b) = &mut w.book_links {
            b.from = s.rel.clone();
        }
        let head = format!("{} {} {}\n\n", "=".repeat(level), writer::escape(&s.title), section_label(n, s));
        match s.role {
            // the folder notes' text has no number in its headings, and they are not in the contents (BOOK-014)
            Role::Intro | Role::Part => {
                if s.role == Role::Part {
                    body.push_str(&head);
                }
                body.push_str("#[\n#set heading(numbering: none, outlined: false)\n");
                body.push_str(&w.blocks(&s.blocks));
                body.push_str("]\n\n");
            }
            Role::Chapter if s.part == Part::Front => {
                body.push_str("#[\n#set heading(numbering: none)\n");
                body.push_str(&head);
                body.push_str(&w.blocks(&s.blocks));
                body.push_str("]\n\n");
            }
            Role::Chapter => {
                if s.part == Part::Appendix && appendix.is_none() {
                    appendix = Some(s.seg);
                    appendix_used = true;
                    body.push_str(&format!("#[\n#set heading(numbering: shale-appendix({level}))\n#counter(heading).update((..c) => (c.pos() + (0,) * {level}).slice(0, {}) + (0,))\n", level - 1));
                }
                body.push_str(&head);
                body.push_str(&w.blocks(&s.blocks));
            }
        }
        // the pictures of the note, read where the note links them
        for name in std::mem::take(&mut w.out.files) {
            let target = name.strip_prefix(&w.image_prefix).unwrap_or(&name);
            let abs = super::reads::picture_abs(vault, s.rel.as_deref(), target);
            // only a file inside the vault is opened (SEC-087)
            let path = match abs.map(|a| super::reads::vault_file(&vault.root, &a)) {
                Some(Ok(p)) => p,
                Some(Err(e)) => {
                    w.warn(format!("The picture {target} could not be read ({e})"));
                    continue;
                }
                None => {
                    w.warn(format!("The picture {target} is not a file of the vault"));
                    continue;
                }
            };
            // an LFS pointer is no picture: Typst would fail on its text, so the export says what to do instead (SYNC-099)
            if let Some(words) = crate::git::lfs::not_downloaded_words(&path) {
                return Err(words);
            }
            match super::reads::picture(&path) {
                Ok(()) => {
                    files.insert(name, FileItem::Host(path));
                }
                Err(e) => w.warn(format!("The picture {target} could not be read ({e})")),
            }
        }
        // the SVG files of the diagrams (MERM-012, MERM-015)
        for (name, svg) in std::mem::take(&mut w.out.diagrams) {
            files.insert(name, FileItem::Text(svg.into_bytes()));
        }
        // the pictures from the web that were fetched into the cache (EDIT-186)
        for (name, uri) in std::mem::take(&mut w.out.web) {
            match super::reads::web_picture(&uri, &web_files) {
                Ok(path) => {
                    files.insert(name, FileItem::Host(path));
                }
                Err(e) => w.warn(format!("The picture {uri} could not be read ({e})")),
            }
        }
        if let Some(p) = progress {
            p.done.store(n + 1, Ordering::SeqCst);
        }
    }
    if appendix.is_some() {
        body.push_str("]\n\n");
    }
    // no marker: the bibliography is at the end when anything is cited
    if !marked && bib.is_some() && body.contains("#cite(") {
        body.push_str(&w.block(&Block::Marker(Marker::Bibliography)));
    }
    let mut head = String::new();
    head.push_str(&template.call(&fm, Some(&plan.title), lang, &mut w.out.warnings));
    if !w.callouts.is_empty() {
        head.push_str(&writer::callout_helper(&w.callouts));
    }
    if appendix_used {
        head.push_str(APPENDIX_HELPER);
    }
    warnings.append(&mut w.out.warnings);
    // one font for the whole book: the top folder note's (or the dialog's fields), else the vault's; a chapter's own is a warning (BOOK-022, TYP-008)
    let note_of = |rel: &Path| markdown::export_prep::note_text_quiet(vault, rel).into_owned();
    let top_rel = plan.note.as_deref().or(plan.intro.as_deref());
    let chapters: Vec<(String, Values)> = plan.notes().iter().filter(|rel| Some(rel.as_path()) != top_rel).map(|rel| (rel.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), Values::of_note(&note_of(rel)))).collect();
    let top_values = opts.font_note.clone().unwrap_or_else(|| top_rel.map(|rel| Values::of_note(&note_of(rel))).unwrap_or_default());
    let chosen = fonts::choose(&vault.root, top_values, Some(chapters), opts.fonts.as_deref());
    warnings.extend(chosen.warnings.iter().cloned());
    let source = fonts::insert_rules(&format!("{head}\n{body}"), &chosen.rules(!template.source.is_empty()));
    if !template.source.is_empty() {
        files.insert(template.file.to_string(), FileItem::Text(template.source.as_bytes().to_vec()));
    }
    files.insert("refs.bib".to_string(), FileItem::Text(bib.map(|(text, _)| text).unwrap_or_default().into_bytes()));
    stop()?;
    Ok(Written { source, files, warnings, font_files: chosen.files })
}
