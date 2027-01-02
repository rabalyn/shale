pub(crate) mod blocks;
pub(crate) mod board;
pub(crate) mod book;
pub(crate) mod book_dialog;
pub(crate) mod book_export;
pub(crate) mod credits;
pub(crate) mod diagram;
pub(crate) mod export;
pub(crate) mod export_dialog;
pub(crate) mod export_fonts;
pub(crate) mod note_export;
pub(crate) mod render_limits;
pub(crate) mod tex;
// the Typst engine (ADR-0053, ADR-0073): the writer and the export are Shale's, the compiler is the Typst add-on
pub(crate) mod typst;
pub(crate) mod view;
pub(crate) mod write;

#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod book_nested_tests;
#[cfg(test)]
mod book_order_tests;
#[cfg(test)]
mod book_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
pub(crate) mod credits_tests;
#[cfg(test)]
mod diagram_embed_tests;
#[cfg(test)]
mod export_fonts_tests;
#[cfg(test)]
mod hayro_tests;
#[cfg(test)]
mod own_text_tests;
#[cfg(test)]
mod thesis_tests;
