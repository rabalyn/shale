//! A folder's book through a LaTeX template (BOOK-013…BOOK-016): the structure commands by depth
//! for the book and the article family, the folder notes' and the top note's text, the anchors and
//! the links between the chapters, the embeds of different folders, the fields from the top folder
//! note, and the kinds that cannot hold a folder. Against LuaLaTeX itself: `book_env_tests.rs`.

use super::book::*;
use super::catalogue_tests::tuda_kinds;
use super::dialog::TexExport;
use super::sets::*;
use super::writer::Document;
use super::writer_tests::{fields, kind, tuda_set};
use crate::pdf::book;
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;
use test_dir::TestDir;

/// A vault in a temporary folder with these files (in subfolders as their names say).
fn vault(tag: &str, files: &[(&str, &[u8])]) -> (Vault, TestDir) {
    let dir = TestDir::new(&format!("texbook-{tag}"));
    for (name, bytes) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    (Vault::open(&dir).unwrap(), dir)
}

/// The book of the folder `Book` as a kind of the tuda set.
fn write_as(v: &Vault, kind_id: &str, opts: &ExportOptions, given: &[(&str, &str)]) -> Result<Document, String> {
    let set = tuda_set(SetSettings::default());
    let plan = book::plan(v, Path::new("Book")).unwrap();
    write_book(&BookRequest { vault: v, plan: &plan, opts, set: &set, kind: kind(&set, kind_id), fields: &fields(given), fonts: None })
}

fn tex_of(v: &Vault, kind_id: &str, opts: &ExportOptions) -> String {
    write_as(v, kind_id, opts, &[("author", "Ada")]).unwrap_or_else(|e| panic!("{e}")).tex
}

/// Where a piece of text is in the document, so tests can check the order.
fn at(tex: &str, what: &str) -> usize {
    tex.find(what).unwrap_or_else(|| panic!("{what:?} is not in\n{tex}"))
}

/// A book with an introduction, chapters in the top folder, a part with a folder note and a part inside it.
fn handbook(tag: &str) -> (Vault, TestDir) {
    vault(
        tag,
        &[
            ("Book/index.md", b"---\ntitle: Handbook\n---\nIntro text\n## Intro head\n"),
            ("Book/Getting started.md", b"# Getting started\nStart here\n## First steps\n"),
            ("Book/Appendix.md", b"The end\n"),
            ("Book/R&D/R&D.md", b"Part intro text\n## Note on the part\n"),
            ("Book/R&D/Lists.md", b"---\nnumbered-headings: false\n---\n## Bullets\n### Deeper\n"),
            ("Book/R&D/Deep/x.md", b"## In x\n"),
        ],
    )
}

// spec: BOOK-018
#[test]
fn the_introduction_of_a_latex_book_starts_a_page_after_the_contents_unless_asked_otherwise() {
    let (v, _dir) = handbook("tocbreak");
    for kind_id in ["thesis", "pub"] {
        let on = tex_of(&v, kind_id, &ExportOptions::for_note());
        // a book has no heading that sets the running head of the introduction's page: it is emptied (BOOK-032)
        let mark = if kind_id == "thesis" { "\\markboth{}{}" } else { "" };
        assert!(on.contains(&format!("\\tableofcontents\n\\newpage\n\n\\shaleanchor{{shale-1}}{mark}\nIntro text")), "{kind_id}: {on}");
        assert_eq!(on.matches("\\tableofcontents").count(), 1);
        let off = tex_of(&v, kind_id, &ExportOptions { toc_break: false, ..ExportOptions::for_note() });
        assert!(off.contains("\\tableofcontents\n\\shaleanchor{shale-1}\nIntro text") && !off.contains("\\newpage"), "{kind_id}: {off}");
    }
    // no contents: no break
    assert!(!tex_of(&v, "thesis", &ExportOptions { toc: false, ..ExportOptions::for_note() }).contains("\\newpage"));
}

// spec: BOOK-014
#[test]
fn a_book_kind_has_parts_for_the_subfolders_chapters_for_the_notes_and_the_headings_below() {
    let (v, _dir) = handbook("book");
    let tex = tex_of(&v, "thesis", &ExportOptions::for_note());
    // the reading order by name: Appendix, Getting started, R&D (Deep, Lists); the intro first
    let order = [
        "\\maketitle\n\\tableofcontents\n\\newpage\n\n\\shaleanchor{shale-1}\\markboth{}{}\nIntro text",
        "\\section*{Intro head}\\shaleanchor{shale-1-1}\n\n",
        "\\chapter{Appendix}\\shaleanchor{shale-2}\n\nThe end",
        "\\chapter{Getting started}\\shaleanchor{shale-3}\n\nStart here",
        "\\section{First steps}\\shaleanchor{shale-3-1}\n",
        "\\part{R\\&D}\\shaleanchor{shale-4}\n\nPart intro text",
        "\\chapter*{Note on the part}\\shaleanchor{shale-4-1}\n\\markboth{Note on the part}{Note on the part}\n\n",
        "\\chapter{Deep}\\shaleanchor{shale-5}\n",
        "\\section{x}\\shaleanchor{shale-6}\n\n\\subsection{In x}\\shaleanchor{shale-6-1}\n",
        "\\chapter{Lists}\\shaleanchor{shale-7}\n\n\\section{Bullets}\\shaleanchor{shale-7-1}\n\n\\subsection{Deeper}\\shaleanchor{shale-7-2}\n",
    ];
    let places: Vec<usize> = order.iter().map(|o| at(&tex, o)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "in reading order: {places:?}\n{tex}");
    assert_eq!(tex.matches("Getting started}").count(), 1, "the heading that says the chapter's title is not repeated\n{tex}");
    assert!(tex.contains("\\setcounter{tocdepth}{2}") && tex.trim_end().ends_with("\\end{document}"), "{tex}");
    // a book without subfolders has no part
    let (flat, _flat_dir) = vault("flat", &[("Book/a.md", b"## A head\n"), ("Book/b.md", b"text\n")]);
    let tex = tex_of(&flat, "phd", &ExportOptions::for_note());
    assert!(!tex.contains("\\part") && tex.contains("\\chapter{a}\\shaleanchor{shale-1}") && tex.contains("\\section{A head}") && tex.contains("\\chapter{b}"), "{tex}");
}

// spec: BOOK-014
#[test]
fn an_article_kind_starts_the_same_structure_at_sections() {
    let (v, _dir) = handbook("article");
    let tex = tex_of(&v, "report", &ExportOptions::for_note());
    let order = [
        "\\subsection*{Intro head}",
        "\\section{Appendix}\\shaleanchor{shale-2}",
        "\\section{Getting started}\\shaleanchor{shale-3}",
        "\\subsection{First steps}",
        "\\section{R\\&D}\\shaleanchor{shale-4}",
        "\\subsection*{Note on the part}",
        "\\subsection{Deep}\\shaleanchor{shale-5}",
        "\\subsubsection{x}\\shaleanchor{shale-6}",
        "\\paragraph{In x}\\shaleanchor{shale-6-1}",
        "\\subsection{Lists}\\shaleanchor{shale-7}",
        "\\subsubsection{Bullets}",
        "\\paragraph{Deeper}",
    ];
    let places: Vec<usize> = order.iter().map(|o| at(&tex, o)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "in reading order: {places:?}\n{tex}");
    assert!(!tex.contains("\\part") && !tex.contains("\\chapter") && tex.contains("\\setcounter{tocdepth}{3}"), "{tex}");
}

// spec: TEX-037, TEX-035
#[test]
fn the_department_logo_is_in_a_book_too_when_the_slot_is_filled_and_the_box_is_on() {
    let (v, _dir) = handbook("dept");
    let set_with = |filled: bool| {
        let mut set = tuda_set(SetSettings::default());
        set.department_logo = filled.then(|| "department_logo.png".to_string());
        set
    };
    let tex = |filled: bool, wanted: bool| {
        let set = set_with(filled);
        let plan = book::plan(&v, Path::new("Book")).unwrap();
        let opts = ExportOptions { department_logo: wanted, ..ExportOptions::for_note() };
        write_book(&BookRequest { vault: &v, plan: &plan, opts: &opts, set: &set, kind: kind(&set, "thesis"), fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap().tex
    };
    assert!(tex(true, true).contains("\\addTitleBoxLogo*{\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}"));
    for (filled, wanted) in [(false, true), (true, false)] {
        assert!(!tex(filled, wanted).contains("department_logo"), "slot filled {filled}, box {wanted}");
    }
}

// spec: BOOK-014, BOOK-006
#[test]
fn the_books_numbering_and_contents_decide_and_a_notes_own_switch_does_not() {
    let (v, _dir) = handbook("numbers");
    // numbering off: everything starred, and still in the contents
    let tex = tex_of(&v, "thesis", &ExportOptions { numbered_headings: false, ..ExportOptions::for_note() });
    for want in [
        "\\part*{R\\&D}\\shaleanchor{shale-4}\n\\addcontentsline{toc}{part}{R\\&D}\n",
        "\\chapter*{Appendix}\\shaleanchor{shale-2}\n\\addcontentsline{toc}{chapter}{Appendix}\n",
        "\\section*{Bullets}\\shaleanchor{shale-7-1}\n\\addcontentsline{toc}{section}{Bullets}\n",
    ] {
        assert!(tex.contains(want), "{want:?} in\n{tex}");
    }
    // a folder note's headings are never in the contents
    assert!(tex.contains("\\chapter*{Note on the part}\\shaleanchor{shale-4-1}\n\\markboth{Note on the part}{Note on the part}\n\n") && !tex.contains("{Note on the part}\n\\addcontentsline"), "{tex}");
    // no contents: no \tableofcontents and nothing added to it
    let tex = tex_of(&v, "thesis", &ExportOptions { numbered_headings: false, toc: false, ..ExportOptions::for_note() });
    assert!(!tex.contains("\\tableofcontents") && !tex.contains("\\addcontentsline") && !tex.contains("tocdepth"), "{tex}");
    // numbering on: `numbered-headings: false` of Lists does not change the book's
    let tex = tex_of(&v, "thesis", &ExportOptions { numbered_headings: true, ..ExportOptions::for_note() });
    assert!(tex.contains("\\section{Bullets}\\shaleanchor{shale-7-1}"), "{tex}");
}

// spec: BOOK-016
#[test]
fn links_to_notes_of_the_book_are_hyperlinks_to_their_anchors_and_others_are_text() {
    let (v, _dir) = vault(
        "links",
        &[
            ("Outside.md", b"not in the book\n"),
            ("Book/a.md", b"See [[b]], [[b#Grid|the grid]], [[b#Nowhere|no heading]], [[Part]], [[Outside]], [[Missing]], [c](c.md), [[#Local]] and [web](https://e.com).\n## Local\n| x |\n| --- |\n| [[p]] |\n"),
            ("Book/b.md", b"## Grid\nBack to [[a]][^1].\n\n[^1]: Also [[a#Local]].\n"),
            ("Book/c.md", b"c\n"),
            ("Book/Part/Part.md", b"Folder note\n"),
            ("Book/Part/p.md", b"p\n"),
        ],
    );
    let tex = tex_of(&v, "thesis", &ExportOptions::for_note());
    // a = shale-1, b = shale-2, c = shale-3, Part = shale-4, p = shale-5
    for want in [
        "\\hyperlink{shale-2}{\\textcolor[RGB]{26,95,180}{b}}",
        "\\hyperlink{shale-2-1}{\\textcolor[RGB]{26,95,180}{the grid}}",
        "\\hyperlink{shale-2}{\\textcolor[RGB]{26,95,180}{no heading}}",
        "\\hyperlink{shale-4}{\\textcolor[RGB]{26,95,180}{Part}}",
        "\\hyperlink{shale-3}{\\textcolor[RGB]{26,95,180}{c}}",
        "\\hyperlink{shale-1-1}{\\textcolor[RGB]{26,95,180}{Local}}",
        "\\hyperlink{shale-5}{\\textcolor[RGB]{26,95,180}{p}}",
        "\\hyperlink{shale-1}{\\textcolor[RGB]{26,95,180}{a}}",
        "\\footnote{Also \\hyperlink{shale-1-1}{",
        "\\href{https://e.com}{web}",
    ] {
        assert!(tex.contains(want), "{want:?} in\n{tex}");
    }
    assert!(tex.contains("}, \\textcolor[RGB]{26,95,180}{Outside}, \\textcolor[RGB]{192,28,40}{Missing}, "), "links outside the book are link-coloured text (TEX-032)\n{tex}");
    // every anchor a link goes to is in the document
    for name in tex.match_indices("\\hyperlink{").map(|(i, _)| tex[i + 11..].split('}').next().unwrap().to_string()) {
        assert!(tex.contains(&format!("\\shaleanchor{{{name}}}")), "{name} has an anchor\n{tex}");
    }
}

fn png(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(8, 4, image::Rgba([rgb[0], rgb[1], rgb[2], 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

// spec: BOOK-015
#[test]
fn embeds_of_the_same_name_in_different_folders_are_two_files_and_one_file_is_written_once() {
    let (red, blue) = (png([200, 0, 0]), png([0, 0, 200]));
    let (v, _dir) = vault("embeds", &[("Book/A/one.md", b"![[pic.png]]\n"), ("Book/A/pic.png", &red), ("Book/B/two.md", b"![[pic.png]]\n\n![[pic.png]]\n"), ("Book/B/pic.png", &blue), ("Book/c.md", b"![[A/pic.png]]\n\n![[gone.png]]\n")]);
    let doc = write_as(&v, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap();
    let names: Vec<&str> = doc.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["picture-1.png", "picture-2.png"], "one file per picture of the vault, named by the writer");
    assert_eq!((&doc.files[0].1, &doc.files[1].1), (&red, &blue), "A's picture and B's picture");
    assert_eq!((doc.tex.matches("{picture-1.png}").count(), doc.tex.matches("{picture-2.png}").count()), (2, 2), "{}", doc.tex);
    assert_eq!(doc.warnings, ["missing: gone.png"], "a missing embed is a warning, as for a note");
}

// spec: BOOK-015
#[test]
fn the_fields_come_from_the_dialog_then_the_top_folder_note_then_the_books_title() {
    let note = b"---\ntitle: The Handbook\nsubtitle: All of it\nauthor: [Ada, Bob]\ndate: 2026-11-17\nexport: false\n---\nNot printed\n";
    let (v, dir) = vault("fields", &[("Book/index.md", note), ("Book/a.md", b"a\n")]);
    let tex = write_as(&v, "report", &ExportOptions::for_note(), &[]).unwrap().tex;
    for want in ["\\title{The Handbook}", "\\subtitle{All of it}", "\\author{Ada \\and Bob}", "\\date{2026-11-17}"] {
        assert!(tex.contains(want), "{want:?} in\n{tex}");
    }
    assert!(!tex.contains("Not printed") && !tex.contains("shale-1}\nNot"), "a folder note with export: false still gives the fields but is not printed\n{tex}");
    let tex = write_as(&v, "report", &ExportOptions::for_note(), &[("author", "Carol"), ("title", "")]).unwrap().tex;
    assert!(tex.contains("\\author{Carol}") && tex.contains("\\title{The Handbook}"), "the dialog's value first, an empty one is none\n{tex}");
    // no folder note: the folder's name is the title, and a required field without a value stops it
    let (bare, _bare_dir) = vault("fields-bare", &[("Book/a.md", b"a\n")]);
    assert!(write_as(&bare, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap().tex.contains("\\title{Book}"));
    let e = write_as(&bare, "thesis", &ExportOptions::for_note(), &[]).unwrap_err();
    assert!(e.starts_with("“Author” is empty"), "{e}");
    // the dialog starts with the same values
    std::fs::create_dir_all(dir.join("templates/tex")).unwrap();
    let kinds: Vec<(&str, &str)> = tuda_kinds().iter().map(|(id, text)| (*id, *text)).collect();
    super::sets_tests::make_set(&dir, "tuda", super::sets_tests::META, &kinds);
    let plan = book::plan(&v, Path::new("Book")).unwrap();
    let mut t = TexExport::for_folder(&dir, plan.title.clone(), std::str::from_utf8(note).unwrap(), Some(("tuda".into(), "report".into())));
    assert_eq!((t.values["title"].as_str(), t.values["author"].as_str(), t.values["subtitle"].as_str(), t.values["date"].as_str()), ("The Handbook", "Ada \\and Bob", "All of it", "2026-11-17"));
    t.select_kind("thesis");
    assert_eq!(t.kind, "thesis");
}

// spec: BOOK-013
#[test]
fn only_kinds_of_the_article_and_book_family_hold_a_folder() {
    let set = tuda_set(SetSettings::default());
    let holding: Vec<&str> = set.kinds.iter().filter(|(_, k)| holds_a_folder(k)).map(|(id, _)| id.as_str()).collect();
    let mut sorted = holding.clone();
    sorted.sort();
    assert_eq!(sorted, ["exercise", "phd", "pub", "report", "thesis"]);
    let (v, dir) = vault("kinds", &[("Book/a.md", b"a\n")]);
    for k in ["beamer", "letter", "poster", "sciposter", "leaflet", "announcement"] {
        let e = write_as(&v, k, &ExportOptions::for_note(), &[("author", "Ada")]).unwrap_err();
        assert!(e.contains("cannot hold a folder") && e.contains(ONLY_ARTICLES_AND_BOOKS), "{k}: {e}");
    }
    // the dialog of a folder: a kind that cannot hold it is not chosen, by name or by the last export
    let kinds: Vec<(&str, &str)> = tuda_kinds().iter().map(|(id, text)| (*id, *text)).collect();
    super::sets_tests::make_set(&dir, "tuda", super::sets_tests::META, &kinds);
    let mut t = TexExport::for_folder(&dir, "Book".into(), "", Some(("tuda".into(), "beamer".into())));
    assert_eq!(t.kind, "pub", "the test page's kind instead of the slides");
    t.select_kind("letter");
    assert_eq!(t.kind, "pub", "a letter cannot be chosen");
    let beamer = &t.current_set().unwrap().kinds.iter().find(|(id, _)| id == "beamer").unwrap().1;
    assert!(!t.allows(beamer) && TexExport::new(&dir, "x".into(), "", None).allows(beamer), "a note's dialog has every kind");
    // a set with no kind that can hold a folder: no kind, so no export
    super::sets_tests::make_set(&dir, "slides", &super::sets_tests::META.replace("Test set", "Slides only"), &[("talk", "name = \"Talk\"\nmapping = \"beamer\"\nclass = \"my\"\n")]);
    let mut t = TexExport::for_folder(&dir, "Book".into(), "", Some(("slides".into(), "talk".into())));
    t.status = super::dialog::TexStatus::Ready("x".into());
    assert_eq!((t.current_set().unwrap().id.as_str(), t.kind.as_str(), t.current_kind().is_none(), t.can_export(&crate::busy::Busy::default())), ("slides", "", true, false));
}

// spec: BOOK-022
#[test]
fn book_022_a_book_has_one_font_the_top_notes_and_a_chapters_own_is_ignored_with_a_warning() {
    use super::fonts::FontInput;
    use crate::fonts::resolve::Values;
    let (v, _dir) = vault(
        "fonts",
        &[
            ("Book/index.md", b"---\ntitle: Handbook\nprint-font: Libertinus Serif\n---\nIntro text\n"),
            ("Book/Getting started.md", b"---\nprint-font: Chapter Font\nprint-font-mono: Chapter Mono\n---\n# Getting started\nStart here\n"),
            ("Book/Part/Part.md", b"---\nprint-font-sans: Part Sans\n---\nPart intro\n"),
            ("Book/Part/Lists.md", b"## Bullets\n"),
        ],
    );
    let set = tuda_set(SetSettings::default());
    let plan = book::plan(&v, Path::new("Book")).unwrap();
    let input = FontInput { vault: Values { mono: Some("Vault Mono".into()), ..Values::default() }, ..FontInput::default() };
    let doc = write_book(&BookRequest { vault: &v, plan: &plan, opts: &ExportOptions::for_note(), set: &set, kind: kind(&set, "thesis"), fields: &fields(&[("author", "Ada")]), fonts: Some(&input) }).unwrap();
    assert!(doc.tex.contains("\\setmainfont{Libertinus Serif}\n"), "the top folder note's font sets the book: {}", doc.tex);
    assert!(doc.tex.contains("\\setmonofont{Vault Mono}\n"), "the vault's where the top note says nothing, not the chapter's: {}", doc.tex);
    assert!(!doc.tex.contains("Chapter Font") && !doc.tex.contains("Chapter Mono") && !doc.tex.contains("Part Sans") && !doc.tex.contains("\\setsansfont"), "{}", doc.tex);
    assert_eq!(doc.tex.matches("\\setmainfont").count(), 1, "one font for the whole book, front and appendix included");
    let said: Vec<&String> = doc.warnings.iter().filter(|w| w.contains("sets its own font")).collect();
    assert_eq!(said.len(), 2, "the chapter and the part's note: {:?}", doc.warnings);
    assert!(said.iter().any(|w| w.contains("Getting started")) && said.iter().any(|w| w.contains("Part")), "{said:?}");
    // without a setting of the vault the code keeps the template's font
    let plain = write_book(&BookRequest { vault: &v, plan: &plan, opts: &ExportOptions::for_note(), set: &set, kind: kind(&set, "thesis"), fields: &fields(&[("author", "Ada")]), fonts: Some(&FontInput::default()) }).unwrap();
    assert!(plain.tex.contains("\\setmainfont{Libertinus Serif}") && !plain.tex.contains("\\setmonofont"), "{}", plain.tex);
}

// ---------------------------------------------------------------- the thesis syntax of a book (#649)

/// The thesis `Thesis` of the vault as a book of the thesis kind of the tuda set.
fn thesis_doc(v: &Vault) -> Document {
    let set = tuda_set(SetSettings::default());
    let plan = book::plan(v, Path::new("Thesis")).unwrap();
    write_book(&BookRequest { vault: v, plan: &plan, opts: &ExportOptions::for_note(), set: &set, kind: kind(&set, "thesis"), fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap_or_else(|e| panic!("{e}"))
}

// spec: BOOK-020
#[test]
fn book_020_the_tex_book_counts_per_chapter_or_continuously_and_warns_with_the_names_of_the_notes() {
    use super::thesis_tests::three_chapters;
    let (v, _dir) = three_chapters("tex-numbers", "", &[]);
    let d = thesis_doc(&v);
    // the labels of every chapter and the references across them, in the words of the document
    for want in [
        "\\label{sec:one}",
        "\\label{fig:one}",
        "\\label{fig:two}",
        "\\label{tbl:t}",
        "\\label{eq:e}",
        "\\label{sec:method}",
        "\\cref{fig:two}",
        "\\cref{tbl:t}",
        "\\cref{sec:three}",
        "\\cref{fig:one}",
        "\\labelcref{fig:one}",
        "\\cref{sec:two}",
        "\\cref{eq:e}",
    ] {
        assert!(d.tex.contains(want), "{want} in\n{}", d.tex);
    }
    assert!(!d.tex.contains("\\counterwithout") && !d.tex.contains("\\counterwithin"), "a book class counts per chapter already");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    // continuous: the top folder note says so; a chapter's own property says nothing
    let (v2, _dir2) = three_chapters("tex-continuous", "float-numbering: continuous\n", &[("Thesis/Two.md", "---\nfloat-numbering: chapter\ntable-caption: below\n---\n# Two {#sec:two}\n\n![[plot.png|Second plot]]{#fig:two}\n")]);
    let d = thesis_doc(&v2);
    assert!(d.tex.contains("\\counterwithout{figure}{chapter}") && d.tex.contains("\\counterwithout{equation}{chapter}"), "{}", d.tex);
    assert!(!d.tex.contains("\\counterwithin"), "{}", d.tex);
    assert!(d.tex.contains("\\captionsetup[table]{position=above}") || d.tex.contains("position=top"), "the top note's caption positions: {}", d.tex);
    // what does not resolve in the book names the note
    let two = "# Two\n\n![[plot.png|Again]]{#fig:one}\n\nSee @fig:nowhere and [@zzz].\n";
    let (v3, _dir3) = three_chapters("tex-warn", "", &[("Thesis/Two.md", two)]);
    let w = thesis_doc(&v3).warnings;
    for want in [
        "The label {#fig:one} is in “One” and again in “Two”: the first one counts",
        "The note “Two” refers to @fig:nowhere and no note of the book has {#fig:nowhere}: it stays text",
        "The key “zzz” cited in the note “Two” is not in the bibliography: the citation stays text",
    ] {
        assert!(w.iter().any(|m| m == want), "{want} in {w:?}");
    }
}

// spec: BOOK-021
#[test]
fn book_021_the_tex_book_prints_one_bibliography_and_a_chapters_own_is_a_warning() {
    use super::thesis_tests::three_chapters;
    let (v, _dir) = three_chapters("tex-bib", "citation-style: numeric\n", &[("Thesis/Three.md", "---\nbibliography: other.bib\n---\n# Three {#sec:three}\n\nCited [@lamport1994].\n")]);
    let d = thesis_doc(&v);
    assert_eq!(d.tex.matches("\\printbibliography").count(), 1, "{}", d.tex);
    assert_eq!(d.tex.matches("\\addbibresource{").count(), 1, "{}", d.tex);
    assert_eq!(d.files.iter().filter(|(n, _)| n.ends_with(".bib")).count(), 1, "the top note's file only");
    assert_eq!(d.tex.matches("\\autocite{lamport1994}").count(), 2, "a key cited in two chapters is written in both and printed once");
    assert!(d.tex.contains("\\autocite{knuth1984}"), "the top note's citation: {}", d.tex);
    assert!(d.warnings.iter().any(|w| w == "The note “Three” names a bibliography of its own: a book has one, the top folder note's or the vault's default, so it is ignored"), "{:?}", d.warnings);
    // the marker of a chapter puts it there, once
    let two = "# Two {#sec:two}\n\nBack to [@lamport1994].\n\n<!-- shale: bibliography -->\n\nAfter.\n";
    let (v2, _dir2) = three_chapters("tex-marker", "", &[("Thesis/Two.md", two)]);
    let d = thesis_doc(&v2);
    assert_eq!(d.tex.matches("\\printbibliography").count(), 1, "{}", d.tex);
    assert!(d.tex.find("\\printbibliography").unwrap() < d.tex.find("After.").unwrap(), "at the marker: {}", d.tex);
}

// spec: LINK-009
#[test]
fn link_009_a_link_to_a_block_of_another_note_of_the_book_goes_to_its_anchor() {
    let (v, _dir) = vault("blocklinks", &[("Book/a.md", b"See [[b#^claim|the claim]] and [[b#^gone|none]].\n"), ("Book/b.md", b"## Grid\nThe claim ^claim %%hidden%%\n\nTail\n")]);
    let tex = tex_of(&v, "thesis", &ExportOptions::for_note());
    assert!(tex.contains("\\shaleanchor{shale-2-b-claim}"), "{tex}");
    assert!(tex.contains("\\hyperlink{shale-2-b-claim}{\\textcolor[RGB]{26,95,180}{the claim}}"), "{tex}");
    assert!(tex.contains("\\hyperlink{shale-2}{\\textcolor[RGB]{26,95,180}{none}}"), "an unknown block goes to the note: {tex}");
    assert!(!tex.contains("^claim") && !tex.contains("hidden"), "{tex}");
}

// ---------------------------------------------------------------- a book of its own inside a book (BOOK-026, #773)

/// A guide with a thesis folder inside it, both with the label `sec:x` and the key `k` (an entry of its own each).
pub(super) fn guide_with_thesis(tag: &str) -> (Vault, TestDir) {
    let bib = |title: &str| format!("@book{{k, author = {{Meier, Anna}}, title = {{{title}}}, date = {{2020}}, publisher = {{P}}}}\n");
    let (guide_bib, thesis_bib) = (bib("Guideentry"), bib("Thesisentry"));
    vault(
        tag,
        &[
            ("Book/index.md", b"---\ntitle: The Guide\norder: [Intro, Thesis, Zebra]\nbibliography: outer.bib\n---\nGuide words.\n"),
            ("Book/Intro.md", b"# Intro\n\n## Alphaplace {#sec:x}\n\nGuide sees @sec:x and [@k].\n"),
            ("Book/Zebra.md", b"# Zebra\n\nAfter the thesis.\n"),
            ("Book/outer.bib", guide_bib.as_bytes()),
            ("Book/Thesis/Thesis.md", b"---\ntitle: The Thesis\nbibliography: refs.bib\n---\nThesis words.\n"),
            ("Book/Thesis/Abstract.md", b"---\nthesis-part: abstract\n---\nNested abstract text.\n"),
            ("Book/Thesis/Chapter.md", b"# Chapter\n\n## Betaplace {#sec:x}\n\nThesis sees @sec:x and [@k].\n"),
            ("Book/Thesis/Extra.md", b"---\nthesis-part: appendix\n---\n# Extra\n\nNested appendix text.\n"),
            ("Book/Thesis/refs.bib", thesis_bib.as_bytes()),
        ],
    )
}

/// The guide with the books of their own as parts (or left out), as a kind of the tuda set.
pub(super) fn guide_doc(v: &Vault, kind_id: &str, include: bool) -> Document {
    let set = tuda_set(SetSettings::default());
    let opts = ExportOptions { include_books: include, ..ExportOptions::for_note() };
    let plan = book::plan_with(v, Path::new("Book"), include).unwrap();
    write_book(&BookRequest { vault: v, plan: &plan, opts: &opts, set: &set, kind: kind(&set, kind_id), fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap_or_else(|e| panic!("{e}"))
}

// spec: BOOK-026
#[test]
fn book_026_the_tex_book_prints_a_book_of_its_own_as_a_part_with_a_refsection_labels_and_files_of_its_own() {
    let (v, _dir) = guide_with_thesis("tex-nested");
    // left out as before: nothing of it, one bibliography
    let left = guide_doc(&v, "thesis", false);
    assert!(!left.tex.contains("Nested abstract text") && !left.tex.contains("refsection") && left.tex.matches("\\printbibliography").count() == 1, "{}", left.tex);
    // included: its front matter first, its appendix last, in place
    let d = guide_doc(&v, "thesis", true);
    let t = &d.tex;
    let order = ["Guide sees", "Thesis words.", "Nested abstract text.", "Thesis sees", "Nested appendix text.", "After the thesis."];
    let places: Vec<usize> = order.iter().map(|s| at(t, s)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "{order:?} at {places:?} in {t}");
    // the thesis cites in a refsection of its own, which looks in its own file and prints its bibliography at the end of the part
    assert_eq!((t.matches("\\begin{refsection}[bibliography-b1-1.bib]").count(), t.matches("\\end{refsection}").count()), (1, 1), "{t}");
    assert_eq!(t.matches("\\printbibliography").count(), 2, "{t}");
    assert!(at(t, "\\begin{refsection}") < at(t, "Thesis words.") && at(t, "Nested appendix text.") < at(t, "\\end{refsection}") && at(t, "\\end{refsection}") < at(t, "After the thesis."), "{t}");
    assert!(t.matches("\\addbibresource{bibliography-1.bib}").count() == 1 && !t.contains("\\addbibresource{bibliography-b1"), "the nested file is only the refsection's: {t}");
    assert_eq!(d.files.iter().filter(|(n, _)| n.ends_with(".bib")).map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["bibliography-1.bib", "bibliography-b1-1.bib"]);
    assert_eq!(t.matches("\\autocite{k}").count(), 2, "{t}");
    // the same label in two books is two labels
    for want in ["\\label{sec:x}", "\\label{b1-sec:x}", "\\cref{sec:x}", "\\cref{b1-sec:x}"] {
        assert_eq!(t.matches(want).count(), 1, "{want} in {t}");
    }
    // the abstract has no number and no roman pages inside a part, and the appendix is lettered inside its part only
    assert!(t.contains("\\chapter*{Abstract}") && !t.contains("\\frontmatter"), "{t}");
    let (open, close) = (at(t, "\\appendix"), at(t, "\\setcounter{chapter}{\\shalesaved}"));
    assert!(open < at(t, "Nested appendix text.") && at(t, "Nested appendix text.") < close && close < at(t, "After the thesis."), "{t}");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
}

// spec: EDIT-186, BOOK-013
#[test]
fn edit_186_a_latex_book_has_the_web_images_of_the_cache_as_files_with_the_box_ticked_and_a_failed_one_a_link_and_one_warning() {
    let cache = TestDir::new("texbook-web-cache");
    let (hit, miss) = ("https://example.invalid/hit.png", "https://example.invalid/miss.png");
    let _web_dir = crate::web_images::testing::set_job_dir(&cache);
    crate::web_images::testing::cache_picture(&cache, hit);
    let one = format!("## One\n\n![Sea]({hit})\n\n![Gone]({miss})\n");
    let two = format!("## Two\n\nagain ![Sea]({hit}) and ![Gone]({miss})\n");
    let (v, _d) = vault("web", &[("Book/One.md", one.as_bytes()), ("Book/Two.md", two.as_bytes())]);
    let write = |web_images: bool| write_as(&v, "pub", &ExportOptions { web_images, ..ExportOptions::for_note() }, &[("author", "Ada")]).unwrap_or_else(|e| panic!("{e}"));
    let on = write(true);
    assert!(on.tex.matches("\\includegraphics").count() >= 2 && on.files.len() == 1, "the picture of both chapters is one file: {}", on.tex);
    assert!(on.tex.contains("\\href{https://example.invalid/miss.png}{Gone}"), "the failed image is a link with its alt text: {}", on.tex);
    assert_eq!(on.warnings.iter().filter(|w| w.contains(miss)).count(), 1, "{:?}", on.warnings);
    let off = write(false);
    assert!(!off.tex.contains("\\includegraphics") && off.files.is_empty() && !off.warnings.iter().any(|w| w.contains("could not be included")), "{:?}", off.warnings);
}

/// A book of two chapters that refer to each other and to a section, an abstract and an equation (BOOK-032, #1297): the
/// introduction of the top folder note is only a reference.
fn referring_book(tag: &str) -> (Vault, TestDir) {
    vault(
        tag,
        &[
            ("Book/index.md", b"---\ntitle: The Book\n---\nThe first chapter is @sec:one.\n"),
            ("Book/Abstract.md", b"---\nthesis-part: abstract\n---\n# Abstract {#sec:abstract}\n\nShort.\n"),
            ("Book/One.md", b"# One {#sec:one}\n\nSee @sec:two and @sec:abstract.\n\n$$ a = b $$ {#eq:e}\n"),
            ("Book/Two.md", b"# Two {#sec:two}\n\n## Inner {#sec:inner}\n\nBack to @sec:one, @sec:inner and @eq:e, as [@sec:one; @sec:two].\n"),
        ],
    )
}

// spec: BOOK-032
#[test]
fn book_032_with_numbering_off_a_reference_to_a_heading_prints_its_title_and_its_label_is_an_anchor() {
    let (v, _dir) = referring_book("refs-off");
    let tex = tex_of(&v, "thesis", &ExportOptions { numbered_headings: false, ..ExportOptions::for_note() });
    // a `\label` after a starred heading has no number to name, so `\cref` would print `??`
    assert!(!tex.contains("\\label{sec:") && !tex.contains("\\cref{sec:") && !tex.contains("\\labelcref{sec:"), "{tex}");
    for want in [
        "\\chapter*{One}",
        "\\shaleanchor{sec:one}",
        "\\shaleanchor{sec:two}",
        "\\shaleanchor{sec:inner}",
        // the introduction's text and the chapters' texts
        "The first chapter is \\hyperlink{sec:one}{One}.",
        "See \\hyperlink{sec:two}{Two} and \\hyperlink{sec:abstract}{Abstract}.",
        "Back to \\hyperlink{sec:one}{One}, \\hyperlink{sec:inner}{Inner}",
        // a group of references is the titles, one after the other
        "\\hyperlink{sec:one}{One}, \\hyperlink{sec:two}{Two}",
    ] {
        assert!(tex.contains(want), "{want:?} in\n{tex}");
    }
    // an equation is still numbered by the class and referred to by number
    assert!(tex.contains("\\label{eq:e}") && tex.contains("\\cref{eq:e}"), "{tex}");
}

// spec: BOOK-032
#[test]
fn book_032_with_numbering_on_only_the_headings_without_a_number_are_referred_to_by_title() {
    let (v, _dir) = referring_book("refs-on");
    let tex = tex_of(&v, "thesis", &ExportOptions::for_note());
    for want in [
        "\\label{sec:one}",
        "\\label{sec:two}",
        "\\label{sec:inner}",
        "The first chapter is \\cref{sec:one}.",
        "See \\cref{sec:two} and \\hyperlink{sec:abstract}{Abstract}.",
        "\\cref{sec:one,sec:two}",
        // the abstract is front matter: starred whatever the numbering, so its label is an anchor
        "\\chapter*{Abstract}",
        "\\shaleanchor{sec:abstract}",
    ] {
        assert!(tex.contains(want), "{want:?} in\n{tex}");
    }
    assert!(!tex.contains("\\label{sec:abstract}"), "{tex}");
}

// spec: BOOK-032, BOOK-020
#[test]
fn book_032_a_book_without_numbers_counts_its_floats_on_and_says_so() {
    let (v, _dir) = referring_book("floats-off");
    let doc = write_as(&v, "thesis", &ExportOptions { numbered_headings: false, ..ExportOptions::for_note() }, &[("author", "Ada")]).unwrap();
    // `\chapter*` does not count, so per chapter would be `0.1`
    assert!(doc.tex.contains("\\counterwithout{equation}{chapter}"), "{}", doc.tex);
    let said = "The headings of the book are not numbered, so its figures, tables and equations are numbered continuously, not per chapter";
    assert!(doc.warnings.iter().any(|w| w == said), "{:?}", doc.warnings);
    // numbering on: per chapter, the class's own way, and nothing to say
    let doc = write_as(&v, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap();
    assert!(!doc.tex.contains("\\counterwithout") && !doc.warnings.iter().any(|w| w == said), "{:?}\n{}", doc.warnings, doc.tex);
    // numbering off and `float-numbering: continuous` asked for: the same, without the warning
    let (v2, _dir2) = vault("floats-off-continuous", &[("Book/index.md", b"---\nfloat-numbering: continuous\n---\n"), ("Book/One.md", b"# One\n\n$$ a = b $$ {#eq:e}\n")]);
    let doc = write_as(&v2, "thesis", &ExportOptions { numbered_headings: false, ..ExportOptions::for_note() }, &[("author", "Ada")]).unwrap();
    assert!(doc.tex.contains("\\counterwithout{equation}{chapter}") && !doc.warnings.iter().any(|w| w == said), "{:?}", doc.warnings);
}

// spec: BOOK-032
#[test]
fn book_032_a_starred_chapter_sets_the_running_head_and_the_text_after_the_contents_has_none() {
    let (v, _dir) = referring_book("heads");
    let tex = tex_of(&v, "thesis", &ExportOptions { numbered_headings: false, ..ExportOptions::for_note() });
    // the chapter's title is the head, after its listing in the contents; `\chapter*` alone keeps the one of the page before
    assert!(tex.contains("\\chapter*{One}\\shaleanchor{shale-3}\\shaleanchor{sec:one}\n\\addcontentsline{toc}{chapter}{One}\n\\markboth{One}{One}\n"), "{tex}");
    // the top folder note's text, on the page after the contents, is not under "Inhaltsverzeichnis"
    assert!(tex.contains("\\newpage\n\n\\shaleanchor{shale-1}\\markboth{}{}\nThe first chapter"), "{tex}");
    // numbered chapters set it themselves
    let tex = tex_of(&v, "thesis", &ExportOptions::for_note());
    assert!(tex.contains("\\chapter{One}") && !tex.contains("\\chapter*{One}"), "{tex}");
    // an article has no chapters and no mark to set
    let tex = tex_of(&v, "report", &ExportOptions { numbered_headings: false, ..ExportOptions::for_note() });
    assert!(!tex.contains("\\markboth"), "{tex}");
}

// spec: OWN-020, BOOK-013
#[test]
fn own_020_no_file_of_a_latex_book_holds_a_version_of_the_person_not_even_the_chapter_that_embeds_the_note_and_a_marker_without_a_partner_ends_the_book_with_the_note_named() {
    let (v, _dir) = vault(
        "own020",
        &[
            ("Book/index.md", b"---\ntitle: Handbook\n---\nIntro text\n"),
            ("Book/A.md", b"# A\ntext of a\n\n<!-- shale: mine -->\n## h\nSECRET\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n"),
            ("Book/B.md", b"# B\n![[A#h]]\n\n![[A]]\n"),
        ],
    );
    let doc = write_as(&v, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap();
    assert!(!doc.tex.contains("SECRET") && !doc.tex.contains("shale: check") && doc.tex.contains("text of a"), "{}", doc.tex);
    assert!(doc.warnings.iter().any(|w| w.contains("of your versions") && w.contains("not exported")), "{:?}", doc.warnings);
    // the chapter with a marker that has no partner: its text is not read, the book says which note and line
    let (v, _dir) = vault("own020-bad", &[("Book/index.md", b"---\ntitle: H\n---\nIntro\n"), ("Book/C.md", b"# C\n\n<!-- shale: mine -->\nSECRET\n")]);
    let doc = write_as(&v, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap();
    assert!(!doc.tex.contains("SECRET"), "{}", doc.tex);
    assert!(doc.warnings.iter().any(|w| w.contains("C.md") && w.contains("line 3")), "{:?}", doc.warnings);
}

// spec: PDF-051
#[test]
fn pdf_051_a_raw_tag_with_an_address_is_not_printed_in_a_chapter_of_the_latex_book_and_the_warning_is_one_line_for_the_note() {
    use crate::markdown::html_out_tests::{KEPT, NOTE, PRIVATE_BITS};
    let (v, _d) = vault("pdf051", &[("Book/index.md", b"---\ntitle: H\n---\nIntro\n"), ("Book/One.md", NOTE.as_bytes())]);
    // (taking `markdown::export_prep::raw_html_out` out of `tex::book` prints every address)
    let doc = write_as(&v, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap();
    for bit in PRIVATE_BITS {
        assert!(!doc.tex.contains(bit), "{bit} is in the TeX: {}", doc.tex);
    }
    for word in KEPT {
        assert!(doc.tex.contains(word), "{word} is not in the TeX: {}", doc.tex);
    }
    let said: Vec<&String> = doc.warnings.iter().filter(|w| w.contains("not a web address")).collect();
    assert!(said.len() == 1 && said[0].contains("One.md") && said[0].contains("lines 3, 5, 7, 9"), "{:?}", doc.warnings);
}

// spec: EDIT-316
#[test]
fn edit_316_no_comment_mark_pairs_across_the_notes_of_a_latex_book() {
    use crate::block_cuts_tests::cross_note::*;
    let (v, _d) = vault("e316", &[("E.md", E.as_bytes()), ("E2.md", E2.as_bytes()), ("Book/One.md", HOST_ONE.as_bytes()), ("Book/Two.md", HOST_TWO.as_bytes())]);
    let tex = tex_of(&v, "thesis", &ExportOptions::for_note());
    check("the LaTeX book", &|w| tex.contains(w), &|w| tex.contains(w));
}

// spec: BOOK-014, #1488
#[test]
fn book_014_a_note_that_cannot_be_read_is_no_chapter_of_the_tex_book_and_the_warnings_name_it_once() {
    let (v, _d) = vault("unreadable", &[("Book/Alpha.md", b"# Alpha\n\nalpha words\n"), ("Book/Bad.md", crate::markdown::export_unreadable_tests::DAMAGED)]);
    let doc = write_as(&v, "thesis", &ExportOptions::for_note(), &[("author", "Ada")]).unwrap_or_else(|e| panic!("{e}"));
    assert!(doc.tex.contains("alpha words") && !doc.tex.contains("SECRETTEXT") && !doc.tex.contains("nderungen"), "{}", doc.tex);
    // (removing `plan.unreadable_warnings` in `tex::book::write_book_in_shale` leaves the note out without a word)
    assert_eq!(doc.warnings.iter().filter(|x| x.contains("“Book/Bad.md”")).count(), 1, "{:?}", doc.warnings);
}
