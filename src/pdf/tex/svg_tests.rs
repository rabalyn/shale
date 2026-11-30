//! A formula SVG in the LaTeX export (TEX-066): the TeX it holds is written as math, and its file
//! is not copied into the build folder.

use super::writer_tests::{body_of, doc_with};
use crate::pdf::export::ExportOptions;

/// The bytes of a formula SVG of `tex`, made in a note called `Plan.md`.
fn formula_svg(tex: &str) -> Vec<u8> {
    crate::math::svg::write(tex, false, "Plan.md").unwrap()
}

// spec: TEX-066
#[test]
fn tex_066_a_formula_svg_is_written_as_its_tex_inline_and_on_its_own_line_and_its_file_is_not_copied() {
    let (sum, frac) = (formula_svg(r"\sum_{i=1}^n i"), formula_svg(r"\frac{a}{b}"));
    let files: Vec<(&str, &[u8])> = vec![("sum.svg", &sum), ("frac.svg", &frac)];
    let note = "## S\nIn a line ![[sum.svg]] and again ![[frac.svg|300]] here.\n\n![[frac.svg]]\n\n| A |\n| --- |\n| cell ![[sum.svg]] |\n";
    let out = doc_with(note, "pub", &ExportOptions::for_note(), &[("author", "A")], &files).unwrap();
    let b = body_of(&out.tex);
    assert!(b.contains("In a line \\(\\sum_{i=1}^n i\\) and again \\(\\frac{a}{b}\\) here."), "{b}");
    assert!(b.contains("\\[\n\\frac{a}{b}\n\\]"), "alone on its line it is display math: {b}");
    assert!(b.contains("cell \\(\\sum_{i=1}^n i\\)"), "in a table cell: {b}");
    assert!(!b.contains("includegraphics") && !b.contains("svg"), "no picture and no file name: {b}");
    assert!(out.files.is_empty() && out.warnings.is_empty(), "the SVG is not copied into the build folder: {:?} {:?}", out.files, out.warnings);
    // with embeds off an embed is its link text, as for every embed
    let off = doc_with("A ![[sum.svg]] b\n", "pub", &ExportOptions { embeds: false, ..ExportOptions::for_note() }, &[("author", "A")], &files).unwrap();
    assert!(!body_of(&off.tex).contains("\\sum"), "{}", off.tex);
}

// spec: TEX-066
#[test]
fn tex_066_an_svg_that_is_no_formula_svg_is_not_math_and_tex_that_cannot_be_typeset_is_never_written() {
    let plain = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"/>";
    let out = doc_with("## S\n![[plain.svg]]\n", "pub", &ExportOptions::for_note(), &[("author", "A")], &[("plain.svg", plain)]).unwrap();
    assert!(!body_of(&out.tex).contains("\\["), "{}", out.tex);
    // a file whose TeX Shale cannot typeset is no formula SVG, so nothing of it reaches the document as math
    let hostile = "<svg xmlns=\"http://www.w3.org/2000/svg\"><metadata><shale:math xmlns:shale=\"urn:shale:formula:1\" version=\"1\">\\write18{x}</shale:math></metadata></svg>";
    let out = doc_with("## S\nx ![[bad.svg]] y\n\n![[bad.svg]]\n", "pub", &ExportOptions::for_note(), &[("author", "A")], &[("bad.svg", hostile.as_bytes())]).unwrap();
    let b = body_of(&out.tex);
    assert!(!out.tex.contains("write18") && !b.contains("\\(") && !b.contains("\\["), "{}", out.tex);
}

// spec: TEX-066, TEX-045
#[test]
fn tex_066_a_labelled_formula_svg_is_a_figure_float_with_caption_and_label() {
    let frac = formula_svg(r"\frac{a}{b}");
    let files: Vec<(&str, &[u8])> = vec![("frac.svg", &frac)];
    let note = "## S\nSee @fig:f.\n\n![[frac.svg | A long caption of the formula]]{#fig:f}\n\n![[frac.svg]]\n";
    let out = doc_with(note, "pub", &ExportOptions::for_note(), &[("author", "A")], &files).unwrap();
    let b = body_of(&out.tex);
    let figure = b.split("\\begin{figure}").nth(1).expect("a figure float").split("\\end{figure}").next().unwrap();
    assert!(figure.contains("\\[\n\\frac{a}{b}\n\\]") && !figure.contains("includegraphics"), "{figure}");
    assert!(figure.find("\\frac").unwrap() < figure.find("\\caption{A long caption of the formula}\\label{fig:f}").unwrap(), "{figure}");
    assert_eq!(b.matches("\\begin{figure}").count(), 1, "the unlabelled one is plain display math: {b}");
    assert!(out.files.is_empty(), "{:?}", out.files);
}
