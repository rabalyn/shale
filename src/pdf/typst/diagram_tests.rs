//! A diagram in the Typst export (MERM-012) and in a book of it (MERM-015).

use super::book::write_book;
use super::template;
use super::writer::{write, Options};
use crate::mermaid::export::{file_name, InProcess};
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;
use test_dir::TestDir;

const FLOW: &str = "flowchart LR\n    A[Write] --> B{Link it?}\n    B -->|yes| C[Done]\n";

fn typst(note: &str) -> super::writer::Output {
    write(note, &Options { template: &template::THESIS, bib_file: "refs.bib", bib_keys: None })
}

// spec: MERM-012
#[test]
fn merm_012_a_diagram_is_an_image_of_its_svg_file_that_the_export_writes() {
    let _in_process = InProcess::on();
    let o = typst(&format!("---\nauthor: Ada\n---\n# T\n\nBefore\n\n```mermaid\n{FLOW}```\n\nAfter\n"));
    let name = file_name(FLOW.trim_end());
    assert!(o.source.contains(&format!("image(\"{name}\", width: calc.min(size.width,")) && o.source.contains("pt))"), "{}", o.source);
    assert!(!o.source.contains("flowchart") && !o.source.contains("```"), "the code is not printed: {}", o.source);
    assert!(o.source.contains("Before") && o.source.contains("After"));
    assert_eq!(o.diagrams.len(), 1);
    let (file, svg) = &o.diagrams[0];
    assert_eq!(file, &name);
    assert!(svg.starts_with("<svg ") && svg.contains("Link it?"), "{svg}");
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
    // two equal diagrams are one file
    let twice = typst(&format!("```mermaid\n{FLOW}```\n\n```mermaid\n{FLOW}```\n"));
    assert_eq!(twice.diagrams.len(), 1);
    assert_eq!(twice.source.matches("image(").count(), 2);
}

// spec: MERM-012
#[test]
fn merm_012_a_diagram_is_in_the_pdf_that_typst_compiles() {
    let _in_process = InProcess::on();
    let dir = TestDir::new("typst-diagram-pdf");
    let note = format!("---\nauthor: Ada\n---\n# T\n\n```mermaid\n{FLOW}```\n");
    let engine = super::test_engine::fresh();
    let done = super::export::export(&note, &template::THESIS, None, &dir, &super::reads::Reads { root: &dir, web: &[], cancel: None, engine: Some(&engine), vault: None, people: None }, &Default::default(), None)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(done.pdf.starts_with(b"%PDF") && done.pages >= 1);
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
}

// spec: MERM-012, MERM-003
#[test]
fn merm_012_a_diagram_that_cannot_be_drawn_is_its_code_block_with_a_line_and_a_warning() {
    // not in process: a test is not Shale, so the layout fails with its line
    let o = typst("# T\n\n```mermaid\nflowchart LR\nA-->B\n```\n");
    assert!(o.source.contains("```mermaid\nflowchart LR\nA-->B\n```"), "the code block stays: {}", o.source);
    assert!(o.source.contains("\"Not drawn as a diagram: "), "{}", o.source);
    assert!(o.diagrams.is_empty() && !o.source.contains("image("));
    assert_eq!(o.warnings.iter().filter(|w| w.starts_with("a diagram is printed as its code: ")).count(), 1, "{:?}", o.warnings);
}

// spec: MERM-012
#[test]
fn merm_012_the_labels_of_a_diagram_are_in_the_file_only_and_never_typst() {
    let _in_process = InProcess::on();
    let hostile = "flowchart LR\n    A[\"#read(secret) $x$ *b*\"] --> B[plain]\n";
    let o = typst(&format!("```mermaid\n{hostile}```\n"));
    assert!(!o.source.contains("#read") && !o.source.contains("secret"), "{}", o.source);
    assert_eq!(o.source.matches("image(").count(), 1, "{}", o.source);
    assert!(o.diagrams[0].1.contains("#read(secret)"), "the label is text of the file");
}

fn vault(tag: &str) -> (Vault, TestDir) {
    let dir = TestDir::with_name(&format!("typst-diagram-{tag}"), "vault");
    for (name, text) in [("Book/index.md", "---\ntitle: The Book\nauthor: Ada\n---\nFolder note text.\n".to_string()), ("Book/One.md", format!("# One\n\n```mermaid\n{FLOW}```\n"))] {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

// spec: MERM-015, MERM-012
#[test]
fn merm_015_a_book_has_the_diagram_of_a_chapter_as_a_file_and_names_the_note_of_one_it_cannot_draw() {
    let (v, _d) = vault("book");
    let opts = ExportOptions { typst: Some("thesis"), ..ExportOptions::for_note() };
    let w = {
        let _in_process = InProcess::on();
        write_book(&v, Path::new("Book"), &opts, None).unwrap()
    };
    let name = file_name(FLOW.trim_end());
    assert!(w.source.contains(&format!("image(\"{name}\"")), "{}", w.source);
    assert!(w.files.get(&name).is_some_and(|b| b.text().starts_with(b"<svg ")), "{:?}", w.files.keys().collect::<Vec<_>>());
    assert!(w.warnings.is_empty(), "{:?}", w.warnings);
    // outside the guard the layout fails: the code stays and the warning names the note
    let w = write_book(&v, Path::new("Book"), &opts, None).unwrap();
    assert!(w.source.contains("```mermaid\nflowchart LR"), "{}", w.source);
    assert!(w.warnings.iter().any(|x| x.starts_with("Book/One.md: a diagram is printed as its code: ")), "{:?}", w.warnings);
}
