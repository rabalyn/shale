//! The push state of notes, drawn in the file list (XWIKI-094 to XWIKI-100, #1155, ADR-0068 decision 9). It knows no sink: a source
//! (the XWiki export now, an add-on later, EXT-138) leaves a [`Status`], a time and a list of entries, and the host works out the
//! colours and letters with two things of its own, the current hash of a note and whether the source's rules choose it.
//!
//! - [`model`] is the status as a file: its shape, its limits and the check of every key (ADDON-003).
//! - [`marks`] derives the mark of each note, the strongest mark of each folder and the ghost rows of the notes that are gone.
//! - [`look`] is the tint and the letter of a mark, taken from the theme.

pub mod look;
pub mod marks;
pub mod model;

#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod marks_tests;
#[cfg(test)]
mod model_tests;

pub use marks::{Mark, Marks};
