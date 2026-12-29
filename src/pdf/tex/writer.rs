//! The Markdown to LaTeX writer (TEX-008 to TEX-015): a note and a document kind of a template
//! set in, one `main.tex` and the files it needs out. The kind's manifest (`sets.rs`) says the
//! class, its options, the preamble and the fields; the writer fills the fields from the note's
//! properties and the dialog, sets the headings by the kind's mapping and writes the body block
//! by block (`body.rs`). The front matter is never printed.

use super::body::{Body, NEW_PAGE};
use super::fonts::{self, FontInput, FontOverride, Overrides};
use super::inline::{anchor, Files, Look};
use super::sets::{class_and_preamble, emoji_font, tex_escape, Field, KindManifest, Mapping, SetInfo, SetSettings, EMOJI_FONT_FILE};
use super::thesis::{Input, Thesis};
use crate::fonts::resolve::Values;
use crate::markdown::{self, citations, labels};
use crate::pdf::blocks::{self, Block};
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// What the writer makes: the text of `main.tex`, the files next to it, and what it could not do
/// without saying so (an embed that is missing).
#[derive(Debug, Default)]
pub struct Document {
    pub tex: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<String>,
    /// The font lines of the document (TEX-054): the compile takes one out when TeX cannot find
    /// its font (TEX-057).
    pub fonts: Vec<FontOverride>,
    /// The most pages the kind has (0: no limit): the compile says when the PDF has more (TEX-094).
    pub max_pages: usize,
}

/// What `main.tex` says when a run of emoji is in the text (TEX-041).
const EMOJI_COMMAND: &str = "\\shaleemoji{";

/// The violet bar of a quote and the grey of its text (TEX-042): the built-in export's bar
/// (105, 65, 198 at an alpha of 180) over white, and the quote colour of paper.
const QUOTE_BAR: (u8, u8, u8) = (149, 121, 215);
const QUOTE_INK: (u8, u8, u8) = (85, 85, 85);

impl Document {
    /// The document of `tex` with the files its embeds needed, the emoji font (TEX-041) when the
    /// text has a run of emoji, and the font files and warnings of the font overrides (TEX-055).
    pub(super) fn new(tex: String, files: Files, fonts: Overrides) -> Self {
        let mut list = files.list;
        if tex.contains(EMOJI_COMMAND) {
            list.push((EMOJI_FONT_FILE.to_string(), emoji_font().to_vec()));
        }
        list.extend(fonts.files);
        Document { tex, files: list, warnings: fonts.warnings.into_iter().chain(files.warnings).collect(), fonts: fonts.fonts, max_pages: 0 }
    }
}

/// The note and the choices an export is made from.
pub struct Request<'a> {
    pub vault: &'a Vault,
    pub rel: &'a Path,
    pub text: &'a str,
    pub opts: &'a ExportOptions,
    pub set: &'a SetInfo,
    pub kind: &'a KindManifest,
    /// The values of the dialog's fields by key; an empty one is as good as none.
    pub fields: &'a BTreeMap<String, String>,
    /// What the fonts of the document are decided from (PDF-034); none: the template's own fonts.
    pub fonts: Option<&'a FontInput>,
}

/// The title of a note: its name without `.md` and without a date prefix (VAULT-025).
fn note_title(vault: &Vault, rel: &Path) -> String {
    vault.file(rel).map(|f| f.title()).unwrap_or_else(|| crate::vault::title_of(&rel.to_string_lossy()).to_string())
}

/// What separates the lines of a field's value: `\\` for an address, `\and` for authors.
pub(super) fn joiner(f: &Field) -> &'static str {
    if f.komavar.is_some() || f.command.is_none() {
        "\\\\"
    } else {
        "\\and"
    }
}

/// A value for TeX: split at the separator the field has, each part escaped as text, put
/// together again. Nothing else of the value is ever read as TeX.
fn tex_value(f: &Field, raw: &str) -> String {
    let j = joiner(f);
    raw.split(j).map(|p| tex_escape(p.trim())).collect::<Vec<_>>().join(&format!(" {j} "))
}

/// The value the note's front matter has for a field: the values of its key (and the key
/// `title` for the title), joined by the field's separator.
fn front_value(fm: &[(String, Vec<String>)], f: &Field) -> Option<String> {
    let values = fm.iter().find(|(k, _)| *k == f.key.to_lowercase())?;
    let joined = values.1.iter().map(|v| v.trim()).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(&format!(" {} ", joiner(f)));
    (!joined.is_empty()).then_some(joined)
}

/// What the set's settings give a field when nothing else does: the author and the department
/// the guided setup asked for (TEX-017, TEX-018).
pub fn settings_default(s: &SetSettings, key: &str) -> Option<String> {
    let v = match key {
        "author" => &s.author,
        "department" => &s.department,
        "date" => &s.date,
        _ => return None,
    };
    (!v.trim().is_empty()).then(|| v.trim().to_string())
}

/// What the dialog shows in the fields of a kind before the person changes anything: the
/// note's properties, and for `title` the note's title.
pub fn prefill(title: &str, props: &[(String, Vec<String>)], kind: &KindManifest) -> Vec<(String, String)> {
    kind.fields.iter().map(|f| (f.key.clone(), front_value(props, f).unwrap_or_else(|| if f.key == "title" { title.to_string() } else { String::new() }))).collect()
}

/// [`prefill`] for a note that is a chapter of a book and is exported on its own (BOOK-031): the
/// note's own property first, else the book note's property of the same key, and for `title` the book's
/// title, so the PDF has the book's title page; the third value is whether it came from the book.
/// Only keys that are fields of the kind are taken from the book.
pub fn prefill_in_book(props: &[(String, Vec<String>)], book_title: &str, book_props: &[(String, Vec<String>)], kind: &KindManifest) -> Vec<(String, String, bool)> {
    kind.fields
        .iter()
        .map(|f| match front_value(props, f) {
            Some(own) => (f.key.clone(), own, false),
            None => match front_value(book_props, f).or_else(|| (f.key == "title").then(|| book_title.to_string())) {
                Some(inherited) => (f.key.clone(), inherited, true),
                None => (f.key.clone(), String::new(), false),
            },
        })
        .collect()
}

/// How a kind's headings are written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Family {
    Article,
    Book,
    Beamer,
    Letter,
    /// Text in the poster class, headings without numbers.
    Poster,
    /// Boxes of a tcolorbox poster.
    Boxes,
}

fn family_of(k: &KindManifest) -> Family {
    match k.mapping {
        Mapping::Article => Family::Article,
        Mapping::Book => Family::Book,
        Mapping::Beamer => Family::Beamer,
        Mapping::Letter => Family::Letter,
        Mapping::Poster if k.class.contains("sciposter") => Family::Boxes,
        Mapping::Poster => Family::Poster,
    }
}

/// The level each heading has by nesting from `#`: a heading below a shallower one is one level
/// down from it, however many marks it has, and the first heading is level 1.
pub(super) fn nested_levels(levels: &[usize]) -> Vec<usize> {
    let mut open: Vec<usize> = Vec::new();
    levels
        .iter()
        .map(|&l| {
            while open.last().is_some_and(|&o| o >= l) {
                open.pop();
            }
            open.push(l);
            open.len()
        })
        .collect()
}

/// The sectioning commands from the top: a rank is an index into it (deeper ones repeat the last).
pub(super) const COMMANDS: [&str; 7] = ["part", "chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph"];

/// The rank of `\section` in [`COMMANDS`]: where an article starts, and the book family one above it.
pub(super) const SECTION: usize = 2;

/// The rank of a heading level of a note: level 1 is `\chapter` in a book, `\section` in an article.
fn rank_of(book: bool, level: usize) -> usize {
    level + usize::from(!book)
}

/// The nested levels of the headings of a note (LINK-014). It also tells the thesis syntax which headings have no number, so a reference to one prints
/// its title (BOOK-032): that is known before the first reference is written.
fn heading_levels(blocks: &[Block], thesis: &Thesis, numbered: bool) -> Vec<usize> {
    let levels: Vec<usize> = blocks.iter().filter_map(|b| if let Block::Heading { level, .. } = b { Some(*level) } else { None }).collect();
    for b in blocks {
        if let Block::Heading { text, .. } = b {
            let (class, text) = labels::heading_class(text);
            if !(numbered && class.is_none_or(|c| c == labels::Part::Appendix)) {
                thesis.mark_unnumbered(&text);
            }
        }
    }
    nested_levels(&levels)
}

/// A heading of the article or book family at a rank of [`COMMANDS`]: numbered, or starred and
/// (when the table of contents is there) put into it by hand so it is still listed (TEX-009);
/// `mark` is its anchor (TEX-032, a book's BOOK-016). A starred `\chapter*` sets no running head
/// of its own, so the page would keep the one before it ("Inhaltsverzeichnis"): it sets the title as the
/// head by `\markboth` (BOOK-032).
pub(super) fn heading(rank: usize, numbered: bool, listed: bool, plain: &str, mark: &str) -> String {
    let name = COMMANDS[rank.min(COMMANDS.len() - 1)];
    // paragraphs have no star: the class does not number them anyway
    if numbered || name.ends_with("paragraph") {
        return format!("\\{name}{{{plain}}}{mark}\n\n");
    }
    let add = if listed { format!("\\addcontentsline{{toc}}{{{name}}}{{{plain}}}\n") } else { String::new() };
    let head = if name == "chapter" { format!("\\markboth{{{plain}}}{{{plain}}}\n") } else { String::new() };
    format!("\\{name}*{{{plain}}}{mark}\n{add}{head}\n")
}

/// A heading as a bold line with its anchor (TEX-032), for the places a kind has no headings of its own.
fn bold_line(plain: &str, mark: &str) -> String {
    format!("\\par\\medskip\\noindent{mark}\\textbf{{{plain}}}\\par\\smallskip\n\n")
}

/// The helpers every document has: the packages the body needs, the box of a task, the block of code.
fn helpers(long_tables: bool, columns: bool, emoji: bool, fonts: &[FontOverride]) -> String {
    let mut t = String::from("\\usepackage{graphicx}\n\\usepackage{xcolor}\n\\usepackage[normalem]{ulem}\n\\usepackage{booktabs}\n\\usepackage{tabularx}\n");
    // math (TEX-029): amsmath for matrices, cases, \\dfrac and \\binom, the symbols and \\mathbb of amssymb
    // unless unicode-math (the template's) has them
    t.push_str("\\IfPackageLoadedTF{amsmath}{}{\\usepackage{amsmath}}\n\\IfPackageLoadedTF{unicode-math}{}{\\IfPackageLoadedTF{amssymb}{}{\\usepackage{amssymb}}}\n");
    if long_tables {
        t.push_str("\\usepackage{xltabular}\n");
    }
    if columns {
        t.push_str("\\IfPackageLoadedTF{multicol}{}{\\usepackage{multicol}}\n");
    }
    // (where the writer is the one that loads hyperref, the class has no look for links: no boxes round them, TEX-115)
    t.push_str("\\IfPackageLoadedTF{hyperref}{}{\\usepackage{hyperref}\\hypersetup{hidelinks}}\n\\hypersetup{bookmarksdepth=5}\n");
    // the anchor of a heading (TEX-032): a named target where it is, raised to the line above as
    // `\phantomsection` does, the same in every class (a `\label` would name it by the class)
    t.push_str("\\makeatletter\\newcommand{\\shaleanchor}[1]{\\Hy@raisedlink{\\hyper@anchorstart{#1}\\hyper@anchorend}}\\makeatother\n");
    t.push_str("\\newcommand{\\shaletask}[1]{\\leavevmode{\\setlength{\\fboxsep}{1pt}\\setlength{\\fboxrule}{0.4pt}\\fbox{\\makebox[0.7em][c]{\\rule{0pt}{0.7em}#1}}}}\n");
    // fenced code on a light box (TEX-030): one that breaks across pages where tables may
    let c = super::body::CODE_PAPER;
    t.push_str(&format!("\\usepackage{{tcolorbox}}\n\\definecolor{{shalecodebg}}{{RGB}}{{{},{},{}}}\n", c.r(), c.g(), c.b()));
    t.push_str(if long_tables { "\\tcbuselibrary{skins,breakable}\n" } else { "\\tcbuselibrary{skins}\n" });
    t.push_str(&format!(
        "\\newtcolorbox{{shalecode}}{{{}colback=shalecodebg,colframe=shalecodebg,boxrule=0pt,arc=1pt,left=0.6em,right=0.6em,top=0.4em,bottom=0.4em,before skip=\\medskipamount,after skip=\\medskipamount,before upper={{\\ttfamily\\small\\raggedright\\setlength{{\\parindent}}{{0pt}}\\setlength{{\\parskip}}{{0pt}}\\hyphenchar\\font=-1 }}}}\n",
        if long_tables { "breakable," } else { "" }
    ));
    // a quote (TEX-042): an indent with the violet bar and the grey text of the built-in export
    t.push_str(&format!(
        "\\definecolor{{shalequotebar}}{{RGB}}{{{},{},{}}}\\definecolor{{shalequoteink}}{{RGB}}{{{},{},{}}}\n\\newtcolorbox{{shalequote}}{{{}enhanced,blanker,borderline west={{2.5pt}}{{0pt}}{{shalequotebar}},colupper=shalequoteink,left=1em,right=0pt,top=0pt,bottom=0pt,before skip=\\medskipamount,after skip=\\medskipamount}}\n",
        QUOTE_BAR.0,
        QUOTE_BAR.1,
        QUOTE_BAR.2,
        QUOTE_INK.0,
        QUOTE_INK.1,
        QUOTE_INK.2,
        if long_tables { "breakable," } else { "" }
    ));
    // callouts (TEX-068): a box for each type, with the print palette and the icon of the type
    t.push_str(&super::callout::preamble(long_tables));
    // emoji (TEX-041): a run of them is set in the emoji font that travels in the work folder
    if emoji || !fonts.is_empty() {
        t.push_str("\\IfPackageLoadedTF{fontspec}{}{\\usepackage{fontspec}}\n");
    }
    if emoji {
        t.push_str(&format!("\\newfontface\\shaleemojiface[Path=./]{{{EMOJI_FONT_FILE}}}\n\\DeclareRobustCommand{{\\shaleemoji}}[1]{{{{\\shaleemojiface #1}}}}\n\\pdfstringdefDisableCommands{{\\renewcommand{{\\shaleemoji}}[1]{{#1}}}}\n"));
    }
    // the fonts the note, the book, the set or the vault names (TEX-054): last, so they override what
    // the class and the template set up, and independent of the emoji face above (TEX-056)
    for f in fonts {
        t.push_str(&f.line);
        t.push('\n');
    }
    t
}

/// The values of a kind's fields (TEX-018): the dialog's, else the front matter's (`fm`), else the
/// `title`, else the set's settings, else the manifest's default. Fails with a sentence for the
/// person when a required field has no value.
pub(super) fn field_values<'k>(kind: &'k KindManifest, settings: &SetSettings, fm: &[(String, Vec<String>)], title: &str, dialog: &BTreeMap<String, String>) -> Result<Vec<(&'k Field, Option<String>)>, String> {
    let value = |f: &Field| -> Option<String> {
        let given = dialog.get(&f.key).map(|v| v.trim()).filter(|v| !v.is_empty()).map(str::to_string);
        let found = given
            .or_else(|| front_value(fm, f))
            .or_else(|| (f.key == "title").then(|| title.to_string()))
            .or_else(|| (f.key == "subject" && kind.fields.iter().all(|o| o.key != "title")).then(|| title.to_string()))
            .or_else(|| settings_default(settings, &f.key));
        found.map(|v| tex_value(f, &v)).or_else(|| (!f.default.is_empty()).then(|| f.default.clone()))
    };
    let mut values = Vec::new();
    for f in &kind.fields {
        let v = value(f);
        if f.required && v.is_none() {
            let what = if f.label.is_empty() { f.key.as_str() } else { f.label.as_str() };
            return Err(format!("“{what}” is empty: fill it in the export dialog or add `{}:` to the note's properties", f.key));
        }
        values.push((f, v));
    }
    Ok(values)
}

/// Leave out the heading that only says the title again (PDF-008): the first heading, when it is a
/// `#` with the title's text. A heading with a label (`{#sec:one}`) stays unless `labelled` says it
/// may go too (a chapter of a book, whose heading carries the label, BOOK-020); gives the text of
/// the heading that went.
pub(super) fn drop_title_heading(blocks: &mut Vec<Block>, title: &str, labelled: bool) -> Option<String> {
    let first_heading = blocks.iter().position(|b| matches!(b, Block::Heading { .. }))?;
    let Block::Heading { level: 1, text, .. } = &blocks[first_heading] else { return None };
    let plain = |t: &str| markdown::heading_plain(&if labelled { labels::without_labels(t) } else { t.to_string() }).to_lowercase();
    if plain(text) != markdown::heading_plain(title).to_lowercase() {
        return None;
    }
    match blocks.remove(first_heading) {
        Block::Heading { text, .. } => Some(text),
        _ => None,
    }
}

/// What goes into the preamble after the class and the helpers: the font lines (TEX-054) and what
/// the thesis syntax needs (TEX-044, TEX-045).
pub(super) struct Setup<'a> {
    pub fonts: &'a [FontOverride],
    pub thesis: String,
}

/// The whole document around `main` (what is between `\begin{document}` and `\end{document}`): the
/// kind's lines (`head`, from `class_and_preamble`), the writer's helpers, the depth of the
/// contents when there are any, the fields.
pub(super) fn document(head: String, long_tables: bool, columns: bool, toc_depth: Option<usize>, values: &[(&Field, Option<String>)], setup: &Setup, main: &str) -> String {
    let mut tex = head;
    let emoji = main.contains(EMOJI_COMMAND) || values.iter().any(|(_, v)| v.as_ref().is_some_and(|v| v.contains(EMOJI_COMMAND)));
    tex.push_str(&helpers(long_tables, columns, emoji, setup.fonts));
    tex.push_str(&setup.thesis);
    if let Some(depth) = toc_depth {
        tex.push_str(&format!("\\setcounter{{tocdepth}}{{{depth}}}\n"));
    }
    for (f, v) in values {
        // no \date: the class puts in today's
        if let (Some(c), Some(v)) = (&f.command, v) {
            tex.push_str(&format!("\\{c}{{{v}}}\n"));
        }
    }
    tex.push_str("\\begin{document}\n");
    tex.push_str(main);
    tex.push_str("\\end{document}\n");
    tex
}

/// The depth of the table of contents (TEX-009, TEX-011): `#` to `###` of an article, `#` to `##`
/// below the chapters of a book.
pub(super) fn toc_depth(book: bool) -> usize {
    if book {
        2
    } else {
        3
    }
}

/// Write the note as a document of the kind. Fails with a sentence for the person when a required
/// field has no value.
pub fn write(req: &Request) -> Result<Document, String> {
    // the paper has Shale's colours, whatever the theme of the window (CFG-061)
    tracing::info_span!("flow.tex_export.write", peer = "vault").in_scope(|| {
        crate::theme::with_palette(crate::theme::Palette::shale(), || {
            markdown::export_prep::begin();
            write_in_shale(req)
        })
    })
}

/// A page break means nothing in slides and boxes, where the frames and boxes are the pages (TEX-037), nor does an alignment wrapper, which could end in another frame
/// than it began in (TEX-039).
fn drop_page_breaks(blocks: &mut Vec<Block>, family: Family) {
    if matches!(family, Family::Beamer | Family::Boxes) {
        blocks.retain(|b| *b != Block::PageBreak);
        blocks.retain(|b| !matches!(b, Block::AlignStart(_) | Block::AlignEnd(_)));
    }
}

fn write_in_shale(req: &Request) -> Result<Document, String> {
    // the comments are gone, a carousel of images shows every image, with its caption (TEX-067, TEX-060)
    // the embedded notes are written out first (LINK-019, #766)
    let embedded = markdown::export_embeds::expand(req.vault, req.rel, req.text, crate::markdown::export_scope::Scope::All);
    // the images from the web are fetched into the cache and printed, or stay links (EDIT-186, #793)
    let web = crate::web_images::for_export(&embedded, req.opts.web_images, None);
    let embedded = web.text;
    let prepared = markdown::export_prep::prepare_for_export(&embedded);
    // a raw HTML tag with an address is not printed as characters (PDF-051, #1504)
    let prepared = markdown::export_prep::raw_html_out(&prepared, &crate::vault::rel_to_string(req.rel), req.text);
    let text = &*prepared;
    let (vault, kind) = (req.vault, req.kind);
    let family = family_of(kind);
    let fm = markdown::front_matter_values(text);
    let title = note_title(vault, req.rel);
    let values = field_values(kind, &req.set.settings, &fm, &title, req.fields)?;

    // the blocks, without the heading that only says the title again (PDF-008)
    // the blocks that have an ID are places a link can go to (LINK-009): the IDs are read from the note as it is, its lines are those of the prepared text
    let block_names = super::inline::block_anchors(&embedded, "shale");
    let block_lines: HashMap<usize, String> = block_names.iter().map(|(line, _, name)| (*line, name.clone())).collect();
    let block_anchors: HashMap<String, String> = block_names.into_iter().map(|(_, id, name)| (id, name)).collect();
    let mut blocks = blocks::parse_anchored(text, &block_lines);
    drop_title_heading(&mut blocks, &title, false);
    // a page break means nothing in slides and boxes, where the frames and boxes are the pages (TEX-037)
    drop_page_breaks(&mut blocks, family);
    let numbered = markdown::headings_numbered(text, req.opts.numbered_headings);
    let has_headings = blocks.iter().any(|b| matches!(b, Block::Heading { .. }));
    let toc = req.opts.toc && matches!(family, Family::Article | Family::Book) && has_headings;
    let long_tables = matches!(family, Family::Article | Family::Book | Family::Letter) || (family == Family::Poster && kind.columns <= 1);
    // every heading that is written has an anchor, so a link to it can go there (TEX-032)
    let anchors: HashSet<usize> = blocks.iter().filter_map(|b| if let Block::Heading { line, .. } = b { Some(*line) } else { None }).collect();
    let files = RefCell::new(Files::default());
    let markers = blocks.iter().filter_map(|b| if let Block::Marker(m) = b { Some(*m) } else { None }).collect();
    let (bib, bib_messages) = if text.contains('@') { crate::bibliography::load::load_bib(vault, Some((req.rel, text)), &req.opts.thesis.default_bibliography, false) } else { (None, Vec::new()) };
    let thesis = Thesis::new(Input { top: text, opts: req.opts, set: req.set, kind, book: false, labels: labels::of_note(text), glossary: crate::thesis::glossary::Glossary::of_texts(&[text]), bib, bib_messages, markers, seg: 0 });
    // a footnote in a footnote is written into the outer one (EDIT-318)
    let nested = markdown::footnote_nest::nested_texts(text);
    let look = Look {
        vault,
        rel: req.rel,
        text,
        anchors: &anchors,
        block_anchors: &block_anchors,
        embeds: req.opts.embeds,
        files: &files,
        notes: nested.texts,
        deferred: RefCell::new(None),
        targets: None,
        thesis: (!citations::is_foreign(text)).then_some(&thesis),
    };
    let body = Body::new(look, req.opts, long_tables);
    let plain = |t: &str| tex_escape(&markdown::heading_plain(&labels::without_labels(&labels::heading_class(t).1)));

    // everything between \begin{document} and \end{document}
    let mut main = String::new();
    match family {
        Family::Article | Family::Book | Family::Poster => {
            let mut nested = heading_levels(&blocks, &thesis, numbered).into_iter();
            main.push_str("\\maketitle\n");
            if toc {
                main.push_str("\\tableofcontents\n");
            }
            // the lists of figures and tables follow the contents (TEX-047)
            let lists = thesis.lists();
            main.push_str(&lists);
            // what follows the contents starts a page, which a first page break or heading does not repeat (TEX-040)
            if (toc || !lists.is_empty()) && req.opts.toc_break {
                main.push_str(NEW_PAGE);
            }
            if family == Family::Poster && kind.columns > 1 {
                main.push_str(&format!("\\begin{{multicols}}{{{}}}\n", kind.columns));
            }
            // `{.abstract}` of an article class is its `abstract` environment, open until the next heading (TEX-049)
            let (mut abstract_open, mut appendix_open) = (false, false);
            for (n, b) in blocks.iter().enumerate() {
                if abstract_open && matches!(b, Block::Heading { .. }) {
                    main.push_str("\\end{abstract}\n");
                    abstract_open = false;
                }
                // a heading of the level asked for starts a page, but not the first thing of the note (TEX-038)
                let breaks = matches!(b, Block::Heading { level, .. } if family != Family::Poster && (1..=req.opts.break_before as usize).contains(level)) && n > 0;
                if (breaks || *b == Block::PageBreak) && !main.ends_with(NEW_PAGE) {
                    main.push_str(NEW_PAGE);
                }
                match b {
                    Block::PageBreak => {}
                    Block::Heading { text, line, .. } => {
                        let level = nested.next().unwrap_or(1);
                        // the class of the heading (`{.abstract}`, `{.declaration}`, `{.appendix}`, TEX-049)
                        let (class, text) = labels::heading_class(text);
                        let text = &text;
                        // the label of the heading (`{#sec:x}`) follows its anchor (TEX-045)
                        let mark = format!("{}{}", anchor(*line), thesis.heading_as(text, class == Some(labels::Part::Appendix) && level == 1).1);
                        if class == Some(labels::Part::Abstract) && family == Family::Article {
                            main.push_str(&format!("{mark}\\begin{{abstract}}\n"));
                            abstract_open = true;
                            continue;
                        }
                        if class == Some(labels::Part::Appendix) && !appendix_open && family != Family::Poster {
                            appendix_open = true;
                            main.push_str("\\appendix\n");
                        }
                        // the front matter has no number, in the contents all the same
                        let numbered = numbered && class.is_none_or(|c| c == labels::Part::Appendix);
                        main.push_str(&match family {
                            Family::Poster => heading(rank_of(false, level), false, false, &plain(text), &mark),
                            f => heading(rank_of(f == Family::Book, level), numbered, toc, &plain(text), &mark),
                        });
                    }
                    b => main.push_str(&body.block(b)),
                }
            }
            if abstract_open {
                main.push_str("\\end{abstract}\n");
            }
            main.push_str(&thesis.bibliography_at_end());
            if family == Family::Poster && kind.columns > 1 {
                main.push_str("\\end{multicols}\n");
            }
        }
        Family::Beamer => main.push_str(&beamer(&blocks, &body, &plain)),
        Family::Boxes => main.push_str(&boxes(&blocks, &body, &plain)),
        Family::Letter => main.push_str(&letter(&blocks, &body, &plain, &values)),
    }

    let head = class_and_preamble(kind, &req.set.settings, kind.shows_department_logo(req.set, req.opts.department_logo));
    let font_lines = fonts::overrides(req.fonts, fonts::Source { vault, set: req.set, note: req.opts.font_note.clone().unwrap_or_else(|| Values::of_note(text)), book: false, chapters: Vec::new() });
    let setup = Setup { fonts: &font_lines.fonts, thesis: thesis.preamble() };
    let tex = document(head, long_tables, family == Family::Poster && kind.columns > 1, toc.then(|| toc_depth(family == Family::Book)), &values, &setup, &main);
    drop(body);
    let mut files = files.into_inner();
    files.list.extend(thesis.bib_files());
    files.warnings.extend(thesis.warnings());
    files.warnings.extend(web.warnings);
    files.warnings.extend(markdown::footnote_nest::warnings(&crate::vault::rel_to_string(req.rel), &nested.left));
    files.warnings.extend(markdown::export_prep::take_footnote_notices());
    markdown::export_prep::finish(&mut files.warnings)?;
    Ok(Document { max_pages: kind.max_pages, ..Document::new(tex, files, font_lines) })
}

/// A letter: the recipient, the KOMA variables of the fields, the opening, the text (a heading is a bold line) and the closing.
fn letter(blocks: &[Block], body: &Body, plain: &dyn Fn(&str) -> String, values: &[(&Field, Option<String>)]) -> String {
    let get = |key: &str| values.iter().find(|(f, _)| f.key == key).and_then(|(_, v)| v.clone()).unwrap_or_default();
    let mut main = format!("\\begin{{letter}}{{{}}}\n", get("recipient"));
    for (f, v) in values {
        if let (Some(var), Some(v)) = (&f.komavar, v) {
            main.push_str(&format!("\\setkomavar{{{var}}}{{{v}}}\n"));
        }
    }
    main.push_str(&format!("\\opening{{{}}}\n", get("opening")));
    for b in blocks {
        match b {
            Block::Heading { text, line, .. } => main.push_str(&bold_line(&plain(text), &anchor(*line))),
            b => main.push_str(&body.block(b)),
        }
    }
    main.push_str(&format!("\\closing{{{}}}\n\\end{{letter}}\n", get("closing")));
    main
}

/// Slides: `#` is a section for the navigation and `##` a frame; deeper headings are bold lines
/// in the frame. A note with no `##` has a frame for every `#` (TEX-012). Content before the
/// first heading, and the text between a `#` and its first `##`, goes into a frame of its own.
fn beamer(blocks: &[Block], body: &Body, plain: &dyn Fn(&str) -> String) -> String {
    let frames_are_h2 = blocks.iter().any(|b| matches!(b, Block::Heading { level: 2, .. }));
    let frame_level = if frames_are_h2 { 2 } else { 1 };
    let mut out = String::from("\\maketitle\n");
    let mut open = false;
    // the title of a `#` section, for the frame its text (if it has any) is put into
    let mut section_title: Option<String> = None;
    // the anchors of the headings above the next frame (a `#` section is not on a page of its own):
    // they are the first thing in it (TEX-032)
    let mut marks = String::new();
    let open_frame = |out: &mut String, open: &mut bool, title: Option<String>, marks: &mut String| {
        out.push_str(&format!("\\begin{{frame}}[allowframebreaks]{{{}}}\n", title.unwrap_or_default()));
        if !marks.is_empty() {
            out.push_str(&format!("{}\n", std::mem::take(marks)));
        }
        *open = true;
    };
    let close = |out: &mut String, open: &mut bool| {
        if *open {
            out.push_str("\\end{frame}\n\n");
            *open = false;
        }
    };
    for b in blocks {
        match b {
            Block::Heading { level: 1, text, line } if frames_are_h2 => {
                close(&mut out, &mut open);
                out.push_str(&format!("\\section{{{}}}\n\n", plain(text)));
                section_title = Some(plain(text));
                marks.push_str(&anchor(*line));
            }
            Block::Heading { level, text, line } if *level <= frame_level => {
                close(&mut out, &mut open);
                section_title = None;
                marks.push_str(&anchor(*line));
                open_frame(&mut out, &mut open, Some(plain(text)), &mut marks);
            }
            Block::Heading { text, line, .. } => {
                if !open {
                    open_frame(&mut out, &mut open, section_title.take(), &mut marks);
                }
                out.push_str(&bold_line(&plain(text), &anchor(*line)));
            }
            b => {
                if !open {
                    open_frame(&mut out, &mut open, section_title.take(), &mut marks);
                }
                out.push_str(&body.block(b));
            }
        }
    }
    close(&mut out, &mut open);
    out
}

/// A poster of boxes: every top level heading starts a box with its title, and what is below it,
/// deeper headings as bold lines included, is the box's text; the boxes are in two columns.
fn boxes(blocks: &[Block], body: &Body, plain: &dyn Fn(&str) -> String) -> String {
    let top = blocks.iter().filter_map(|b| if let Block::Heading { level, .. } = b { Some(*level) } else { None }).min().unwrap_or(1);
    let mut cards: Vec<(Option<String>, String)> = Vec::new();
    for b in blocks {
        match b {
            // the box's anchor is the first thing in it (TEX-032)
            Block::Heading { level, text, line } if *level == top => cards.push((Some(plain(text)), format!("{}\n", anchor(*line)))),
            Block::Heading { text, line, .. } => {
                if cards.is_empty() {
                    cards.push((None, String::new()));
                }
                if let Some(c) = cards.last_mut() {
                    c.1.push_str(&bold_line(&plain(text), &anchor(*line)));
                }
            }
            b => {
                if cards.is_empty() {
                    cards.push((None, String::new()));
                }
                let t = body.block(b);
                if let Some(c) = cards.last_mut() {
                    c.1.push_str(&t);
                }
            }
        }
    }
    if cards.is_empty() {
        cards.push((None, String::new()));
    }
    let columns = cards.len().min(2);
    let rows = cards.len().div_ceil(columns);
    let mut out = format!("\\maketitle\n\\begin{{tcbposter}}[poster={{columns={columns},rows={rows},spacing=1cm}}]\n");
    for (i, (title, text)) in cards.iter().enumerate() {
        let title = title.as_ref().map(|t| format!("title={{{t}}}")).unwrap_or_default();
        out.push_str(&format!("\\begin{{posterboxenv}}[{title}]{{name=box{},column={},row={}}}\n{text}\\end{{posterboxenv}}\n\n", i + 1, i % columns + 1, i / columns + 1));
    }
    out.push_str("\\end{tcbposter}\n");
    out
}
