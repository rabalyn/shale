//! The one pass over a note's text before every export (EDIT-154, PDF-043, TEX-067, SITE-085,
//! DOCX-020, BOOK-023): the PDF, the LaTeX, the Word, the site and the book export each call
//! [`prepare_for_export`] first, at one place, and read what it returns.
//!
//! The steps run in a fixed order and keep every line where it was (error messages and thesis labels
//! count lines): the comments go first (so that nothing in a comment is flattened, numbered or
//! cited), then the block IDs `^id` (LINK-009), then a carousel is written out (PDF-040). A later step that gives the whole note a new
//! shape for an export (callouts, escapes, transclusion) is added here.

use std::borrow::Cow;

/// The text of a note as an export reads it.
pub fn prepare_for_export(text: &str) -> Cow<'_, str> {
    let stripped = super::comments::strip(text);
    // the `^id` markers of blocks (LINK-009) come out after the comments, so one in a comment is gone already
    let stripped = match super::blocks::strip(&stripped) {
        Cow::Owned(s) => Cow::Owned(s),
        Cow::Borrowed(_) => stripped,
    };
    let flat = match crate::carousel::flatten(&stripped) {
        Cow::Owned(s) => Some(s),
        Cow::Borrowed(_) => None,
    };
    flat.map_or(stripped, Cow::Owned)
}
