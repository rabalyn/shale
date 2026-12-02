//! A diagram in the LaTeX export (MERM-011) and in a book of it (MERM-015). Against LuaLaTeX itself: `writer_env_tests.rs`.

use super::book::{write_book, BookRequest};
use super::sets::SetSettings;
use super::writer_tests::{doc_with, fields, kind, tuda_set};
use crate::mermaid::export::{file_name_as, InProcess};
use crate::pdf::book;
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;
use test_dir::TestDir;

const FLOW: &str = "flowchart LR\n    A[Write] --> B{Link it?}\n    B -->|yes| C[Done]\n";

// spec: MERM-011
#[test]
fn merm_011_a_diagram_is_a_one_page_pdf_next_to_the_tex_and_an_includegraphics_of_it() {
    let _in_process = InProcess::on();
    let d = doc_with(&format!("# T\n\nBefore\n\n```mermaid\n{FLOW}```\n\nAfter\n"), "pub", &ExportOptions::for_note(), &[("author", "Ada")], &[]).unwrap();
    let name = file_name_as(FLOW.trim_end(), "pdf");
    assert!(d.tex.contains("\\includegraphics[width=") && d.tex.contains(&format!("keepaspectratio]{{{name}}}")), "{}", d.tex);
    assert!(!d.tex.contains("flowchart") && !d.tex.contains("\\begin{shalecode}"), "the code is not printed: {}", d.tex);
    let file = d.files.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("{:?}", d.files.iter().map(|f| &f.0).collect::<Vec<_>>()));
    assert!(file.1.starts_with(b"%PDF"), "a PDF");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    // two equal diagrams are one file
    let twice = doc_with(&format!("```mermaid\n{FLOW}```\n\n```mermaid\n{FLOW}```\n"), "pub", &ExportOptions::for_note(), &[("author", "Ada")], &[]).unwrap();
    assert_eq!(twice.files.iter().filter(|(n, _)| *n == name).count(), 1);
    assert_eq!(twice.tex.matches(&name).count(), 2);
}

// spec: MERM-011, MERM-003
#[test]
fn merm_011_a_diagram_that_cannot_be_drawn_is_the_code_block_of_tex_030_with_a_line_and_a_warning() {
    // not in process: a test is not Shale, so the layout fails with its line
    let d = doc_with("# T\n\n```mermaid\nflowchart LR\nA-->B\n```\n", "pub", &ExportOptions::for_note(), &[("author", "Ada")], &[]).unwrap();
    assert!(d.tex.contains("\\begin{shalecode}") && d.tex.contains("flowchart"), "{}", d.tex);
    assert!(d.tex.contains("Not drawn as a diagram: "), "{}", d.tex);
    assert!(!d.tex.contains("diagram-"), "no picture: {}", d.tex);
    assert_eq!(d.warnings.iter().filter(|w| w.starts_with("Plan.md: a diagram is printed as its code: ")).count(), 1, "{:?}", d.warnings);
}

// spec: MERM-011
#[test]
fn merm_011_the_labels_of_a_diagram_are_in_the_picture_only_and_never_tex() {
    let _in_process = InProcess::on();
    let d = doc_with("```mermaid\nflowchart LR\n    A[\"\\input{/etc/passwd} \\end{document}\"] --> B[x]\n```\n", "pub", &ExportOptions::for_note(), &[("author", "Ada")], &[]).unwrap();
    assert!(!d.tex.contains("passwd"), "{}", d.tex);
    assert_eq!(d.tex.matches("\\end{document}").count(), 1, "{}", d.tex);
}

// spec: MERM-015, MERM-011
#[test]
fn merm_015_a_latex_book_has_the_diagram_of_a_chapter_and_names_the_note_of_one_it_cannot_draw() {
    let dir = TestDir::new("texbook-diagram");
    for (name, text) in [("Book/index.md", "---\ntitle: Handbook\n---\nIntro\n".to_string()), ("Book/One.md", format!("# One\n\n```mermaid\n{FLOW}```\n"))] {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&dir).unwrap();
    let set = tuda_set(SetSettings::default());
    let plan = book::plan(&v, Path::new("Book")).unwrap();
    let opts = ExportOptions::for_note();
    let make = || write_book(&BookRequest { vault: &v, plan: &plan, opts: &opts, set: &set, kind: kind(&set, "thesis"), fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap();
    let name = file_name_as(FLOW.trim_end(), "pdf");
    let d = {
        let _in_process = InProcess::on();
        make()
    };
    assert!(d.tex.contains(&format!("{{{name}}}")) && d.files.iter().any(|(n, b)| *n == name && b.starts_with(b"%PDF")), "{}", d.tex);
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let d = make();
    assert!(d.tex.contains("Not drawn as a diagram: "), "{}", d.tex);
    assert!(d.warnings.iter().any(|w| w.starts_with("Book/One.md: a diagram is printed as its code: ")), "{:?}", d.warnings);
}
