pub(crate) mod blocks;
pub(crate) mod board;
pub(crate) mod book;
pub(crate) mod book_dialog;
pub(crate) mod book_export;
pub(crate) mod diagram;
pub(crate) mod export;
pub(crate) mod export_dialog;
pub(crate) mod export_fonts;
pub(crate) mod note_export;
pub(crate) mod tex;
// the Typst prototype (ADR-0053): its writer is tested in every build, its compiler only exists with `--features typst`
#[cfg(any(test, feature = "typst"))]
pub(crate) mod typst;
pub(crate) mod view;
pub(crate) mod write;

#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod book_nested_tests;
#[cfg(test)]
mod book_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod export_fonts_tests;
#[cfg(test)]
mod thesis_tests;
