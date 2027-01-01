//! `export pdf` makes the PDF that the export dialog's defaults make for the same source (CLI-021). The fonts of these tests are
//! built by `fonts::test_fonts` in the vault's `fonts/`; no test reads the installed fonts.

use crate::actions::test_support::{cli, env};
use crate::busy::Cancel;
use crate::fonts::resolve::Values;
use crate::fonts::test_fonts::Spec;
use crate::pdf::export::{ExportOptions, Paper};
use crate::pdf::export_fonts::ask_now;
use crate::pdf::note_export::{self, What, Work};
use crate::script_pdf::page_text;
use std::path::PathBuf;

/// A vault `v` in a folder of its own with `files`, each a path of parts and its text.
fn vault(tag: &str, files: &[(&[&str], &str)]) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    std::fs::create_dir_all(d.join("v").join(".shale")).unwrap();
    std::fs::write(d.join("v").join(".shale").join("settings.json"), r#"{"version": 1}"#).unwrap();
    for (parts, text) in files {
        let path = parts.iter().fold(d.join("v"), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    d
}

/// The PDF the command writes for `source`, with the setting of numbered headings at `numbered`.
fn command(d: &test_dir::TestDir, source: &str, numbered: bool) -> Vec<u8> {
    command_and_stderr(d, source, numbered).0
}

/// [`command`] with what it wrote on stderr.
fn command_and_stderr(d: &test_dir::TestDir, source: &str, numbered: bool) -> (Vec<u8>, String) {
    let mut world = env(d);
    world.cwd = d.join("v");
    world.config.numbered_headings = numbered;
    let (code, _, err) = cli(&["export", "pdf", source, "-o", "../out.pdf", "--replace"], world);
    assert_eq!(code, 0, "{err}");
    (std::fs::read(d.join("out.pdf")).unwrap(), err)
}

/// Write a font that can be drawn as `v/fonts/<file>`, of the family `family`.
fn font(d: &test_dir::TestDir, family: &'static str, file: &str) {
    const BASE: &[u8] = include_bytes!("../../assets/fonts/LiberationSerif-Regular.ttf");
    Spec::new(family, 400, false).write_on(BASE, &d.join("v").join("fonts"), file);
}

/// Whether a font of the PDF has this PostScript name (with or without the letters of a subset).
fn embeds(pdf: &[u8], name: &str) -> bool {
    String::from_utf8_lossy(pdf).split("/BaseFont /").skip(1).any(|r| r.chars().take_while(|c| !c.is_whitespace() && *c != '/').collect::<String>().ends_with(name))
}

fn media_box(paper: Paper) -> String {
    let [w, h] = paper.size().expect("a paper with a size");
    format!("/MediaBox [0 0 {w:.2} {h:.2}]")
}

fn has_box(pdf: &[u8], paper: Paper) -> bool {
    String::from_utf8_lossy(pdf).contains(&media_box(paper))
}

fn pages(pdf: &[u8]) -> usize {
    String::from_utf8_lossy(pdf).matches("/Type /Page /Parent").count()
}

// spec: CLI-021, PDF-013
#[test]
fn cli_021_export_pdf_of_a_note_takes_the_paper_margins_and_contents_of_its_properties() {
    let body = format!("## Alpha\n\n{}\n", "several plain words ".repeat(12));
    let with = |props: &str| format!("---\n{props}\n---\n{body}");
    let (large, narrow, bare) = (with("print-paper: A3"), with("print-margins: 20 80 20 80"), with("print-toc: false"));
    let d = vault("cli-print-note", &[(&["Plain.md"], &body), (&["Large.md"], &large), (&["Narrow.md"], &narrow), (&["Bare.md"], &bare)]);
    let plain = command(&d, "Plain.md", true);
    assert_ne!(media_box(Paper::A3), media_box(Paper::A4));
    assert!(has_box(&plain, Paper::A4) && !has_box(&plain, Paper::A3));
    // the break: leave `.with_note_properties(&text)` out of the note branch of `actions::export::pdf`
    let large = command(&d, "Large.md", true);
    assert!(has_box(&large, Paper::A3) && !has_box(&large, Paper::A4));
    let narrow = command(&d, "Narrow.md", true);
    assert!(page_text(&narrow).lines().count() > page_text(&plain).lines().count(), "wider margins wrap the text into more lines");
    let bare = command(&d, "Bare.md", true);
    assert!(page_text(&plain).contains("Contents") && !page_text(&bare).contains("Contents"));
    assert_eq!(pages(&bare) + 1, pages(&plain), "no contents page");
}

// spec: CLI-021, CFG-042
#[test]
fn cli_021_export_pdf_of_a_note_numbers_headings_as_the_setting_and_the_note_say() {
    let body = "## Alpha\n\nText.\n";
    let own = format!("---\nnumbered-headings: true\n---\n{body}");
    let d = vault("cli-print-numbering", &[(&["Plain.md"], body), (&["Own.md"], &own)]);
    assert!(page_text(&command(&d, "Plain.md", true)).contains("1 Alpha"));
    // the break: leave `numbered_headings: ctx.env.config.numbered_headings` out of the note branch of `actions::export::pdf`
    let off = page_text(&command(&d, "Plain.md", false));
    assert!(off.contains("Alpha") && !off.contains("1 Alpha"), "{off}");
    let own = page_text(&command(&d, "Own.md", false));
    assert!(own.contains("1 Alpha"), "the note's own property wins: {own}");
}

// spec: CLI-021, PDF-013
#[test]
fn cli_021_export_pdf_of_a_note_is_what_the_options_of_the_dialog_make() {
    let text = "---\nprint-paper: A5\nprint-margins: 10 30 10 30\nprint-font-size: 14\nprint-title: false\nprint-toc: false\nprint-break-before: 2\n---\n## Alpha\n\nText.\n\n## Beta\n\nMore.\n";
    let d = vault("cli-print-dialog", &[(&["Note.md"], text)]);
    // as `ShaleApp::note_export_dialog` makes them
    let opts = ExportOptions { numbered_headings: false, ..ExportOptions::for_note() }.with_note_properties(text);
    let work = Work { root: d.join("v"), rel: PathBuf::from("Note.md"), name: "Note".into(), opts, what: What::Note(text.into()) };
    let dialog = note_export::make(&work, &Cancel::default()).unwrap().bytes;
    // the break: leave `.with_note_properties(&text)` out of the note branch of `actions::export::pdf`
    let line = command(&d, "Note.md", false);
    assert_eq!(page_text(&line), page_text(&dialog));
    assert_eq!(pages(&line), pages(&dialog));
    assert!(has_box(&line, Paper::A5) && has_box(&dialog, Paper::A5));
}

// spec: CLI-021, BOOK-011, BOOK-018
#[test]
fn cli_021_export_pdf_of_a_folder_takes_the_numbering_setting_and_the_contents_break_but_not_the_paper_of_the_top_note() {
    let joined = "---\nfolder-note: true\nprint-toc-page-break: false\nprint-paper: A3\n---\nIntroduction.\n";
    let apart = "---\nfolder-note: true\n---\nIntroduction.\n";
    let chapter = "## Alpha\n\nText.\n";
    let d = vault("cli-print-folder", &[(&["Joined", "index.md"], joined), (&["Joined", "One.md"], chapter), (&["Apart", "index.md"], apart), (&["Apart", "One.md"], chapter)]);
    let apart = command(&d, "Apart", true);
    let numbered = page_text(&apart);
    assert!(numbered.contains("1 One") && numbered.contains("1.1 Alpha"), "{numbered}");
    // the break: leave `numbered_headings: ctx.env.config.numbered_headings` out of the folder branch of `actions::export::pdf`
    let off = page_text(&command(&d, "Apart", false));
    assert!(off.contains("Alpha") && !off.contains("1 One") && !off.contains("1.1 Alpha"), "{off}");
    // the break: leave `.with_toc_break_property(&top)` out of `book_export::export_folder_made`
    let joined = command(&d, "Joined", true);
    assert_eq!(pages(&joined) + 1, pages(&apart), "the introduction is on the page of the contents");
    // the break: add `.with_note_properties(&top)` in `book_export::export_folder_made`: the dialog does not take the paper for a book
    assert!(has_box(&joined, Paper::A4) && !has_box(&joined, Paper::A3));
}

// spec: CLI-021, PDF-034, PDF-037
#[test]
fn cli_021_export_pdf_of_a_note_embeds_the_font_its_property_names_and_warns_of_a_missing_one() {
    let own = "---\nprint-font: fonts/own.ttf\n---\nText.\n";
    let gone = "---\nprint-font: fonts/none.ttf\n---\nText.\n";
    let d = vault("cli-print-font", &[(&["Plain.md"], "Text.\n"), (&["Own.md"], own), (&["Gone.md"], gone)]);
    font(&d, "Test Own", "own.ttf");
    assert!(!embeds(&command(&d, "Plain.md", true), "TestOwn-400"));
    // the break: leave the field `fonts` out of the options of the note branch of `actions::export::pdf`
    assert!(embeds(&command(&d, "Own.md", true), "TestOwn-400"));
    let (_, err) = command_and_stderr(&d, "Gone.md", true);
    assert!(err.contains("fonts/none.ttf"), "{err}");
}

// spec: CLI-021, PDF-034, BOOK-022
#[test]
fn cli_021_export_pdf_takes_the_fonts_of_the_vaults_settings_for_a_note_and_a_folder() {
    let top = "---\nfolder-note: true\nprint-font: Test Top\n---\nIntroduction.\n";
    let d = vault("cli-print-font-vault", &[(&["Plain.md"], "Text.\n"), (&["Book", "One.md"], "Text.\n"), (&["Own", "index.md"], top), (&["Own", "One.md"], "Text.\n")]);
    std::fs::write(d.join("v").join(".shale").join("settings.json"), r#"{"version": 1, "print_font": "Test Set"}"#).unwrap();
    font(&d, "Test Set", "set.ttf");
    font(&d, "Test Top", "top.ttf");
    // the break: leave the field `fonts` out of the options of the note branch of `actions::export::pdf`
    assert!(embeds(&command(&d, "Plain.md", true), "TestSet-400"));
    // the break: leave `ExportOptions { fonts, ..opts }` out of `book_export::export_folder_made`
    assert!(embeds(&command(&d, "Book", true), "TestSet-400"));
    let own = command(&d, "Own", true);
    assert!(embeds(&own, "TestTop-400") && !embeds(&own, "TestSet-400"), "the top folder note's font is the book's");
}

// spec: CLI-021, JOB-040
#[test]
fn cli_021_a_command_reads_no_installed_fonts_when_no_value_needs_them() {
    let d = vault("cli-print-font-scan", &[]);
    font(&d, "Test Set", "set.ttf");
    let root = d.join("v");
    let none = Values::default();
    for (note, settings) in [(none.clone(), none.clone()), (Values::of_fields("serif", "", ""), none.clone()), (Values::of_fields("fonts/none.ttf", "", ""), Values::of_fields("Test Set", "", "Test Set"))] {
        // the break: in `export_fonts::ask_now` read the installed fonts without asking `pending` first
        let ask = ask_now(&root, &note, settings);
        assert!(!ask.catalogue.system_ready && ask.catalogue.system.is_empty(), "{note:?}");
        assert_eq!(ask.catalogue.vault.len(), 1);
    }
}
