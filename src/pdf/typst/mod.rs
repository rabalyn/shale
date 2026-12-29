//! The Typst engine (ADR-0053, #705, ADR-0073, #1026): a Markdown to Typst writer (`writer`), the templates and how a note's properties reach them
//! (`template`), the export of a note (`export`) and of a folder as a book (`book`), which the PDF dialog's engine choice "Typst" and the command line start,
//! and the compile (`compile`): the files the export made are put into the read-only input folder of the Typst add-on, which compiles them to a PDF. The
//! compiler, the 120 crates it needs and its fonts are in the add-on (`crates/shale-addon-typst`), not in Shale (on Windows and macOS the add-on runs inside
//! the process until the sandbox is verified there, #1046).

pub mod book;
pub mod compile;
pub mod export;
pub mod family;
pub mod fonts;
pub mod packages;
pub mod reads;
pub mod template;
pub mod writer;

/// The id of the add-on that has the Typst engine: the note of a missing engine opens its page (EXT-227). The id is data of the engine of the add-on `typst`, as the name of its helper
/// `shale-source-typst` is.
pub const ADDON_ID: &str = "typst";

#[cfg(test)]
mod book_terms_tests;
#[cfg(test)]
mod book_tests;
#[cfg(test)]
mod compile_tests;
#[cfg(test)]
mod diagram_tests;
#[cfg(test)]
mod math_safety_tests;
#[cfg(test)]
pub(crate) mod packages_tests;
#[cfg(test)]
mod reads_tests;
#[cfg(test)]
pub(crate) mod test_engine;
#[cfg(test)]
mod writer_tests;
