//! A folder's book through a LaTeX template (BOOK-013…BOOK-016, #309): the plan of `pdf::book`
//! (parts, chapters, reading order, titles) written as one document of a kind of the article or
//! book family. Parts and chapters are sectioning commands by their depth, the folder notes' text
//! is under their part, the top folder note's text comes before the first chapter, and the wiki
//! links between the notes of the book are `\hyperlink`s to the anchor of a chapter or heading
//! (the anchors of TEX-032, named by their place in the book). The blocks are written by the single
//! note's writer (`writer.rs`, `body.rs`, `inline.rs`).

use super::body::Body;
use super::fonts::{self, FontInput};
use super::inline::{anchor_named, Files, Look, Targets};
use super::sets::{class_and_preamble, tex_escape, KindManifest, Mapping, SetInfo};
use super::thesis::{Input, Thesis};
use super::writer::{document, drop_title_heading, field_values, heading, nested_levels, toc_depth, Document, Setup, SECTION};
use crate::board::resolve::Resolved;
use crate::fonts::resolve::Values;
use crate::markdown::labels::{self, Part, Role as LabelRole, Source};
use crate::markdown::{self, citations};
use crate::pdf::blocks::{self, Block};
use crate::pdf::book::{Item, Nested, Plan};
use crate::pdf::export::ExportOptions;
use crate::vault::{FileKind, Vault};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Why a kind is greyed in the dialog of a folder (BOOK-013).
pub const ONLY_ARTICLES_AND_BOOKS: &str = "A folder is printed as an article or a book: slides, letters and posters take a single note";

/// Whether a kind can hold a folder: the article and the book family (BOOK-013).
pub fn holds_a_folder(kind: &KindManifest) -> bool {
    matches!(kind.mapping, Mapping::Article | Mapping::Book)
}

/// The book and the choices it is written with.
pub struct BookRequest<'a> {
    pub vault: &'a Vault,
    pub plan: &'a Plan,
    pub opts: &'a ExportOptions,
    pub set: &'a SetInfo,
    pub kind: &'a KindManifest,
    /// The values of the dialog's fields by key; an empty one is as good as none.
    pub fields: &'a BTreeMap<String, String>,
    /// What the fonts of the book are decided from (PDF-034); none: the template's own fonts.
    pub fonts: Option<&'a FontInput>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// The top folder's note: text before the first chapter, no heading of its own.
    Intro,
    Part,
    Chapter,
}

/// A part, a chapter or the intro, in reading order, as it is written.
struct Section {
    role: Role,
    /// front matter, an appendix chapter or a chapter (`thesis-part:`, TEX-049)
    part: LabelRole,
    /// The rank of its own heading in the sectioning commands (`\part` is 0); the headings of its
    /// note go below it. The intro has the rank of a chapter of the top folder.
    rank: usize,
    title: String,
    /// Its note (a part's folder note), none for a folder without one.
    rel: Option<PathBuf>,
    text: String,
    /// The note's blocks, the heading that says the title again left out (PDF-008).
    blocks: Vec<Block>,
    /// The heading that was left out, as written: it may carry the chapter's label (`{#sec:one}`).
    title_heading: Option<String>,
    anchor: String,
    /// The blocks of the note that have an ID: the ID in lower case and the name of the anchor (LINK-009).
    block_anchors: Vec<(String, String)>,
    /// the book of its own the section belongs to (BOOK-026, #773): 0 is the exported book, a book of its own that is
    /// printed as a part has the next number. Its labels, citations and bibliography are its own.
    seg: usize,
}

impl Section {
    /// The anchors of the note's headings, in the order of its blocks.
    fn heading_anchor(&self, n: usize) -> String {
        format!("{}-{n}", self.anchor)
    }
}

/// The sections of the plan in reading order (BOOK-014): a subfolder at depth `d` (the top
/// folder's own are 0) has the rank `d` from `\part` in a book and from `\section` in an article;
/// a note is one rank below its folder's part, and directly in the top folder a `\chapter` in a
/// book, a `\section` in an article.
fn sections(vault: &Vault, plan: &Plan, book: bool, web_images: bool) -> (Vec<Section>, Vec<Option<PathBuf>>, Vec<String>) {
    let mut s = Sections { vault, book, web_images, warnings: Vec::new(), out: Vec::new(), seg: 0, books: Vec::new() };
    if let Some(rel) = &plan.intro {
        s.push(Role::Intro, s.chapter_at(0), plan.title.clone(), Some(rel.clone()));
    }
    s.walk(&plan.items, 0);
    // the notes the book left out because they cannot be read are named, once each (#1488)
    s.warnings.extend(plan.unreadable_warnings(vault));
    (s.out, s.books, s.warnings)
}

/// The sections of a plan as they are found.
struct Sections<'v> {
    vault: &'v Vault,
    book: bool,
    /// the box of the dialog: the images from the web are fetched and printed (EDIT-186, #804)
    web_images: bool,
    /// the images from the web that could not be had, once each
    warnings: Vec<String>,
    out: Vec<Section>,
    /// the book of its own that the walk is in (BOOK-026): 0 is the exported book
    seg: usize,
    /// the folder notes of the books of their own met, by their number minus one
    books: Vec<Option<PathBuf>>,
}

impl Sections<'_> {
    /// The rank of a subfolder of the top folder: `\part` in a book, `\section` in an article.
    fn top(&self) -> usize {
        if self.book {
            0
        } else {
            SECTION
        }
    }

    /// The rank of a note at this depth: one below its folder's part, at least `\chapter` in a book.
    fn chapter_at(&self, depth: usize) -> usize {
        self.top() + if self.book { depth.max(1) } else { depth }
    }

    fn push(&mut self, role: Role, rank: usize, title: String, rel: Option<PathBuf>) {
        // a drawing (a card of a board) has no text: its chapter is the drawing, embedded
        let drawing = rel.as_deref().filter(|r| self.vault.file(r).is_some_and(|f| f.kind == FileKind::Drawing));
        let text = match drawing {
            Some(r) => format!("![[{}]]", r.to_string_lossy()),
            // the class of a heading (`{.abstract}`) is not text; a chapter of a book says what it is by `thesis-part:` (TEX-049)
            // (the comments and the ID markers are not text, EDIT-154, LINK-009)
            None => match rel.as_deref().and_then(|r| self.vault.notes.get(r)) {
                Some(n) => {
                    let embedded = markdown::export_embeds::expand(self.vault, rel.as_deref().unwrap_or(std::path::Path::new("")), &n.text, crate::markdown::export_scope::Scope::All);
                    // the images from the web are fetched into the cache and printed, or stay links (EDIT-186, #804)
                    let web = crate::web_images::for_export(&embedded, self.web_images, None);
                    for w in web.warnings {
                        if !self.warnings.contains(&w) {
                            self.warnings.push(w);
                        }
                    }
                    let prepared = markdown::export_prep::prepare_for_export(&web.text);
                    // a raw HTML tag with an address is not printed as characters (PDF-051, #1504)
                    let rel_name = rel.as_deref().map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
                    let text = markdown::labels::strip_heading_classes(&markdown::export_prep::raw_html_out(&prepared, &rel_name, &n.text)).0;
                    self.warnings.extend(markdown::export_prep::notices(&rel.as_deref().map(|r| r.to_string_lossy().into_owned()).unwrap_or_default()));
                    self.warnings.extend(markdown::export_prep::take_footnote_notices());
                    text
                }
                None => String::new(),
            },
        };
        let anchor = format!("shale-{}", self.out.len() + 1);
        let found = match (drawing, rel.as_deref().and_then(|r| self.vault.notes.get(r))) {
            (None, Some(n)) => {
                super::inline::block_anchors(&markdown::export_prep::quietly(|| markdown::export_embeds::expand(self.vault, rel.as_deref().unwrap_or(std::path::Path::new("")), &n.text, crate::markdown::export_scope::Scope::All)), &anchor)
            }
            _ => Vec::new(),
        };
        let lines: HashMap<usize, String> = found.iter().map(|(line, _, name)| (*line, name.clone())).collect();
        let mut blocks = blocks::parse_anchored(&text, &lines);
        let title_heading = if role != Role::Intro { drop_title_heading(&mut blocks, &title, true) } else { None };
        let block_anchors = found.into_iter().map(|(_, id, name)| (id, name)).collect();
        let part = if role == Role::Chapter { LabelRole::of_note(&text) } else { LabelRole::Other };
        self.out.push(Section { role, part, rank, title, rel, text, blocks, title_heading, anchor, block_anchors, seg: self.seg });
    }

    fn walk(&mut self, items: &[Item], depth: usize) {
        for item in items {
            match item {
                Item::Chapter(c) if c.left_out => {}
                // a book of its own is left out unless the export includes it as a part (BOOK-026)
                Item::Part(p) if p.nested == Nested::LeftOut => {}
                Item::Chapter(c) => self.push(Role::Chapter, self.chapter_at(depth), c.title.clone(), Some(c.rel.clone())),
                Item::Part(p) => {
                    // a book of its own is a book of its own once: one inside it shares its bibliography (refsections do not nest)
                    let outer = self.seg;
                    if p.nested == Nested::Included && self.seg == 0 {
                        self.books.push(p.folder_note.clone());
                        self.seg = self.books.len();
                    }
                    self.push(Role::Part, self.top() + depth, p.title.clone(), p.note.clone());
                    self.walk(&p.items, depth + 1);
                    self.seg = outer;
                }
            }
        }
    }
}

/// Where the links of the book go (BOOK-016): every note to its section's anchor, and its headings
/// (the first of a text) to theirs.
fn targets(secs: &[Section]) -> Targets {
    let mut t = Targets::default();
    for s in secs {
        let Some(rel) = &s.rel else { continue };
        let mut heads = HashMap::new();
        for (n, b) in s.blocks.iter().filter(|b| matches!(b, Block::Heading { .. })).enumerate() {
            if let Block::Heading { text, .. } = b {
                heads.entry(markdown::heading_plain(text).to_lowercase()).or_insert_with(|| s.heading_anchor(n + 1));
            }
        }
        for (id, name) in &s.block_anchors {
            heads.entry(format!("^{id}")).or_insert_with(|| name.clone());
        }
        t.notes.insert(rel.clone(), (s.anchor.clone(), heads));
    }
    t
}

/// The end of a book of its own that is printed as a part: its bibliography in its `refsection`, which starts at `at` of `main`
/// (BOOK-026, #773). A book that cited nothing has none.
fn leave_book(main: &mut String, th: &Thesis, at: usize) {
    let close = th.refsection_close();
    if !close.is_empty() {
        main.insert_str(at, &th.refsection_open());
        main.push_str(&close);
    }
}

/// `\appendix` for the appendix chapters of a book of its own: the counter of the book's chapters is saved and restored after
/// them, and the numbers are Arabic again, so the chapters after the part count on (#773).
fn appendix_opened(book: bool) -> String {
    let counter = if book { "chapter" } else { "section" };
    format!("\\makeatletter\\edef\\shalesaved{{\\the\\value{{{counter}}}}}\\appendix\\makeatother\n")
}

/// The end of [`appendix_opened`].
fn appendix_closed(book: bool) -> String {
    if book {
        "\\makeatletter\\setcounter{chapter}{\\shalesaved}\\gdef\\thechapter{\\@arabic\\c@chapter}\\gdef\\@chapapp{\\chaptername}\\makeatother\n".into()
    } else {
        "\\makeatletter\\setcounter{section}{\\shalesaved}\\gdef\\thesection{\\@arabic\\c@section}\\makeatother\n".into()
    }
}

/// The thesis syntax of each book of the document: the exported book and each book of its own that is printed as a part (BOOK-026, ADR-0039).
fn book_theses(req: &BookRequest, secs: &[Section], nested_tops: &[Option<PathBuf>]) -> Vec<Thesis> {
    let (vault, plan, kind) = (req.vault, req.plan, req.kind);
    // the top notes are read without their versions of the person's (OWN-020)
    let quiet = |n: &Path| markdown::export_prep::note_text_quiet(vault, n).into_owned();
    let top_first: Option<(&Path, String)> = plan.note.as_deref().map(|n| (n, quiet(n)));
    let all_text: Vec<&str> = secs.iter().map(|s| s.text.as_str()).collect();
    let mut theses: Vec<Thesis> = Vec::new();
    for seg in 0..=nested_tops.len() {
        let top_owned = if seg == 0 { top_first.clone() } else { nested_tops[seg - 1].as_deref().map(|n| (n, quiet(n))) };
        let top_note = top_owned.as_ref().map(|(n, t)| (*n, t.as_str()));
        let top_text = top_note.map_or("", |(_, t)| t);
        let mine: Vec<&Section> = secs.iter().filter(|s| s.seg == seg).collect();
        let sources: Vec<Source> = mine.iter().map(|s| Source { text: &s.text, role: s.part, title: Some(s.title.as_str()), number: None }).collect();
        let markers = mine.iter().flat_map(|s| s.blocks.iter()).filter_map(|b| if let Block::Marker(m) = b { Some(*m) } else { None }).collect();
        let (bib, bib_messages) = if mine.iter().any(|s| s.text.contains('@')) { crate::bibliography::load::load_bib_in(vault, top_note, &req.opts.thesis.default_bibliography, true, seg) } else { (None, Vec::new()) };
        theses.push(Thesis::new(Input {
            top: top_text,
            opts: req.opts,
            set: req.set,
            kind,
            book: true,
            labels: labels::of_book(&sources, top_note.map(|(_, t)| t)),
            glossary: crate::thesis::glossary::Glossary::of_texts(&all_text),
            bib,
            bib_messages,
            markers,
            seg,
        }));
    }
    theses
}

/// Say which headings of the book have no number (numbering off, the front matter, a folder note's headings): a reference to one prints its title
/// and its label is an anchor (BOOK-032). Known before the text is written, because a reference may come before its heading.
fn mark_unnumbered_headings(secs: &[Section], theses: &[Thesis], numbered: bool) {
    for s in secs {
        let th = &theses[s.seg];
        let chapter = s.role == Role::Chapter && s.part != LabelRole::Front;
        if let Some(h) = s.title_heading.as_deref().filter(|_| !(numbered && s.part != LabelRole::Front)) {
            th.mark_unnumbered(h);
        }
        if !(numbered && chapter) {
            for b in &s.blocks {
                if let Block::Heading { text, .. } = b {
                    th.mark_unnumbered(text);
                }
            }
        }
    }
}

/// Write the book as one document of the kind (BOOK-014…BOOK-016). Fails with a sentence for the
/// person when the kind cannot hold a folder or a required field has no value.
pub fn write_book(req: &BookRequest) -> Result<Document, String> {
    write_with_board(req, None)
}

/// The book, with the board of BOARD-031 on landscape pages in front of the contents when it is one.
pub(super) fn write_with_board(req: &BookRequest, board: Option<&Resolved>) -> Result<Document, String> {
    // the paper has Shale's colours, whatever the theme of the window (CFG-061)
    tracing::info_span!("flow.tex_book.write", peer = "vault").in_scope(|| {
        crate::theme::with_palette(crate::theme::Palette::shale(), || {
            markdown::export_prep::begin();
            write_book_in_shale(req, board)
        })
    })
}

/// One font for the book: the top folder note's, else the set's and the vault's; a chapter's own is ignored (BOOK-022).
fn book_fonts(req: &BookRequest, secs: &[Section]) -> fonts::Overrides {
    let top = req.plan.note.as_deref().map(|n| Values::of_note(&markdown::export_prep::note_text_quiet(req.vault, n))).unwrap_or_default();
    let top = req.opts.font_note.clone().unwrap_or(top);
    let chapters = secs.iter().filter(|s| s.role != Role::Intro && s.rel.is_some()).map(|s| (s.title.clone(), Values::of_note(&s.text))).collect();
    fonts::overrides(req.fonts, fonts::Source { vault: req.vault, set: req.set, note: top, book: true, chapters })
}

fn write_book_in_shale(req: &BookRequest, board: Option<&Resolved>) -> Result<Document, String> {
    let (vault, plan, kind) = (req.vault, req.plan, req.kind);
    if !holds_a_folder(kind) {
        return Err(format!("“{}” cannot hold a folder. {ONLY_ARTICLES_AND_BOOKS}.", kind.name));
    }
    let book = kind.mapping == Mapping::Book;
    // the fields: the dialog, else the top folder note's front matter, else the book's title (BOOK-015)
    let front = plan.note.as_deref().map(|n| markdown::front_matter_values(&markdown::export_prep::note_text_quiet(vault, n))).unwrap_or_default();
    let values = field_values(kind, &req.set.settings, &front, &plan.title, req.fields)?;
    let (secs, nested_tops, web_warnings) = sections(vault, plan, book, req.opts.web_images);
    let targets = targets(&secs);
    // the thesis syntax of the whole book: one bibliography (the top folder note's), the labels of all its notes (ADR-0039);
    // a book of its own that is printed as a part has a thesis document of its own (BOOK-026, #773)
    let theses = book_theses(req, &secs, &nested_tops);
    let thesis = &theses[0];
    // the book's numbering, whatever a note's own front matter says (BOOK-006)
    let (numbered, toc) = (req.opts.numbered_headings, req.opts.toc);
    let plain = |t: &str| tex_escape(&markdown::heading_plain(&labels::without_labels(t)));
    mark_unnumbered_headings(&secs, &theses, numbered);
    // one list of files for all notes: the work folder's files are named by it, so they never collide
    let files = RefCell::new(Files::default());
    files.borrow_mut().warnings.extend(web_warnings);
    // the headings have the book's anchors, not those of a single note (TEX-032)
    let no_anchors = HashSet::new();
    let no_blocks = HashMap::new();
    // the front matter notes come before chapter 1 with roman page numbers, the appendix notes after the last chapter (TEX-049)
    let has_front = secs.iter().any(|s| s.seg == 0 && s.part == LabelRole::Front);
    let mut main = String::new();
    if has_front {
        main.push_str(if book { "\\frontmatter\n" } else { "\\pagenumbering{roman}\n" });
    }
    main.push_str("\\maketitle\n");
    if let Some(board) = board {
        main.push_str(&super::board::pages(board, &targets, toc.then_some(if book { 1 } else { SECTION })));
    }
    if toc {
        main.push_str("\\tableofcontents\n");
    }
    // the lists of figures and tables follow the contents (TEX-047)
    let lists = thesis.lists();
    main.push_str(&lists);
    // the top folder note's text starts a page; a chapter starts one anyway and does not make a second (BOOK-018).
    // A top note that is only list markers (or nothing) has no text to start a page: the lists are chapters
    // of their own, and a break before them would leave an empty page with a stray running head (TEX-051)
    let intro_has_text = secs.iter().find(|s| s.role == Role::Intro).is_none_or(|s| s.blocks.iter().any(|b| !matches!(b, Block::Marker(_))));
    let contents = toc || !lists.is_empty();
    let intro_starts_page = contents && req.opts.toc_break && intro_has_text;
    if intro_starts_page {
        main.push_str(super::body::NEW_PAGE);
    }
    let (mut main_started, mut appendix_started) = (!has_front, false);
    // the book of its own the text is in, and where in `main` its `refsection` starts (BOOK-026, #773); whether the appendix of it is open
    let mut open: Option<(usize, usize)> = None;
    let mut nested_appendix = false;
    for s in &secs {
        let th = &theses[s.seg];
        if nested_appendix && (s.part != LabelRole::Appendix || open.is_none_or(|(seg, _)| seg != s.seg)) {
            main.push_str(&appendix_closed(book));
            nested_appendix = false;
        }
        if let Some((seg, at)) = open.filter(|(seg, _)| *seg != s.seg) {
            leave_book(&mut main, &theses[seg], at);
            open = None;
        }
        if s.seg > 0 && open.is_none() {
            open = Some((s.seg, main.len()));
        }
        // the appendix of a book of its own: lettered inside its part, and the numbers go on as before after it
        if s.seg > 0 && s.part == LabelRole::Appendix && !nested_appendix {
            nested_appendix = true;
            main.push_str(&appendix_opened(book));
        }
        if s.seg == 0 && !main_started && s.role != Role::Intro && s.part != LabelRole::Front {
            main_started = true;
            main.push_str(if book { "\\mainmatter\n" } else { "\\clearpage\\pagenumbering{arabic}\n" });
        }
        if s.seg == 0 && s.part == LabelRole::Appendix && !appendix_started {
            appendix_started = true;
            main.push_str("\\appendix\n");
        }
        // the abstract of an article class is its `abstract` environment, which names itself (TEX-049)
        let abstract_env = !book && s.part == LabelRole::Front && Part::of_note(&s.text) == Some(Part::Abstract);
        if abstract_env {
            main.push_str(&format!("{}\\begin{{abstract}}\n", anchor_named(&s.anchor)));
        }
        match s.role {
            // the text of the top folder note has no heading that sets the running head: on a page of its own it has none,
            // not the contents' (BOOK-032)
            Role::Intro if book && intro_has_text && (intro_starts_page || !contents) => main.push_str(&format!("{}\\markboth{{}}{{}}\n", anchor_named(&s.anchor))),
            Role::Intro => main.push_str(&format!("{}\n", anchor_named(&s.anchor))),
            _ if abstract_env => {}
            _ => {
                // the chapter's own label, when its title line carried one (BOOK-020)
                let label = s.title_heading.as_deref().map(|h| th.heading_as(h, s.part == LabelRole::Appendix).1).unwrap_or_default();
                main.push_str(&heading(s.rank, numbered && s.part != LabelRole::Front, toc, &plain(&s.title), &format!("{}{label}", anchor_named(&s.anchor))));
            }
        }
        let Some(rel) = &s.rel else { continue };
        // a footnote in a footnote is written into the outer one (EDIT-318)
        let nested = markdown::footnote_nest::nested_texts(&s.text);
        files.borrow_mut().warnings.extend(markdown::footnote_nest::warnings(&crate::vault::rel_to_string(rel), &nested.left));
        let look = Look {
            vault,
            rel,
            text: &s.text,
            anchors: &no_anchors,
            block_anchors: &no_blocks,
            embeds: req.opts.embeds,
            files: &files,
            notes: nested.texts,
            deferred: RefCell::new(None),
            targets: Some(&targets),
            thesis: (!citations::is_foreign(&s.text)).then_some(th),
        };
        let body = Body::new(look, req.opts, true);
        // a chapter's headings are numbered and listed like it; a folder note's are neither (BOOK-014)
        let chapter = s.role == Role::Chapter && s.part != LabelRole::Front;
        let levels: Vec<usize> = s.blocks.iter().filter_map(|b| if let Block::Heading { level, .. } = b { Some(*level) } else { None }).collect();
        let mut nested = nested_levels(&levels).into_iter().enumerate();
        for b in &s.blocks {
            match b {
                Block::Heading { text, .. } => {
                    let (n, level) = nested.next().unwrap_or((0, 1));
                    let mark = format!("{}{}", anchor_named(&s.heading_anchor(n + 1)), th.heading(text).1);
                    main.push_str(&heading(s.rank + level, numbered && chapter, toc && chapter, &plain(text), &mark));
                }
                b => main.push_str(&body.block(b)),
            }
        }
        if abstract_env {
            main.push_str("\\end{abstract}\n");
        }
    }
    if nested_appendix {
        main.push_str(&appendix_closed(book));
    }
    if let Some((seg, at)) = open {
        leave_book(&mut main, &theses[seg], at);
    }
    main.push_str(&thesis.bibliography_at_end());
    thesis.take_use_of(&theses[1..]);
    let mut head = class_and_preamble(kind, &req.set.settings, kind.shows_department_logo(req.set, req.opts.department_logo));
    if board.is_some() {
        // the board is on landscape pages of its own (BOARD-031)
        head.push_str(super::board::PREAMBLE);
    }
    let font_lines = book_fonts(req, &secs);
    let setup = Setup { fonts: &font_lines.fonts, thesis: thesis.preamble() };
    let tex = document(head, true, false, toc.then(|| toc_depth(book)), &values, &setup, &main);
    let mut files = files.into_inner();
    for (seg, th) in theses.iter().enumerate() {
        files.list.extend(th.bib_files());
        files.warnings.extend(th.warnings());
        let notes: Vec<crate::thesis::book::Note> =
            secs.iter().filter(|s| s.seg == seg).map(|s| crate::thesis::book::Note { name: &s.title, text: &s.text, top: s.role == Role::Intro || (seg > 0 && s.rel.is_some() && s.rel == nested_tops[seg - 1]) }).collect();
        files.warnings.extend(th.book_warnings(&notes));
    }
    Ok(Document::new(tex, files, font_lines))
}
