//! Paper (DRAW-060 to DRAW-064, DRAW-075): the DIN formats, what a sheet covers of a drawing at a print scale, where the pages of a
//! split are cut and the size of a text on paper. Plain numbers in and out: it knows no editor, no file format and no PDF writer (ADR-0090), so the lines
//! on the canvas and the exported pages come from one place and cannot differ.

mod cuts;
#[cfg(test)]
mod cuts_tests;
mod geometry;
#[cfg(test)]
mod tests;

pub use cuts::{cut_pages, OnPaper};
pub use geometry::{Area, Format, PaperError, Scale, Sheet, Split, MARGIN_MM, MAX_PAGES, MAX_PERCENT, MIN_PERCENT, PT_PER_UNIT};
