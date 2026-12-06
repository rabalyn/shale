//! The Typst engine (ADR-0053, #705): a Markdown to Typst writer (`writer`), the templates and how a
//! note's properties reach them (`template`), and, under the cargo feature `typst` (a default feature),
//! an in-process compile to PDF (`compile`) and the export of a note (`export`), which the PDF dialog's
//! engine choice "Typst" starts. The writer and the templates are plain text and are built (and tested)
//! without the feature; only the compiler, the 120 crates it needs and its fonts are behind it.

pub mod template;
pub mod writer;

#[cfg(feature = "typst")]
pub mod book;
#[cfg(feature = "typst")]
pub mod compile;
#[cfg(feature = "typst")]
pub mod export;
#[cfg(feature = "typst")]
pub mod fonts;
#[cfg(feature = "typst")]
pub mod packages;
#[cfg(feature = "typst")]
pub mod reads;

#[cfg(all(test, feature = "typst"))]
mod book_terms_tests;
#[cfg(all(test, feature = "typst"))]
mod book_tests;
#[cfg(all(test, feature = "typst"))]
mod compile_tests;
#[cfg(all(test, feature = "typst"))]
mod diagram_tests;
#[cfg(all(test, feature = "typst"))]
mod math_safety_tests;
#[cfg(all(test, feature = "typst"))]
pub(crate) mod packages_tests;
#[cfg(all(test, feature = "typst"))]
mod reads_tests;
#[cfg(test)]
mod writer_tests;
