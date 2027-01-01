//! Shared lists (EXT-570, EXT-571, ADR-0091, #1783): lists of things with amounts that people share,
//! drawn as a tab and as a small view of the right side bar, by mouse and by keyboard alone.
//!
//! It knows no protocol, no add-on and no server: what it shows comes through
//! [`crate::list_model::Source`].
//!
//! - [`state`]: what the views keep between frames; [`rows`]: the rows made from the data;
//!   [`act`]: what a key or a click does; [`keys`]: the keys, filled from the key settings.
//! - changing: `edit` gives requests to the source, `adding` reads a typed line, `conflict` asks below an entry, `waiting_view`
//!   shows what waits; [`fields`] draws the text fields.
//! - [`typed_ahead`]: the keys of one frame in the order typed, and what follows the key that opens a field.
//! - [`view`] and `entry_row`: the drawing; [`text`]: the words; [`demo`]: made-up lists for `--view shared-lists`.

pub mod act;
mod adding;
mod conflict;
pub mod demo;
mod demo_change;
pub mod edit;
mod entry_row;
pub mod fields;
pub mod keys;
pub mod rows;
pub mod state;
pub mod text;
pub mod typed_ahead;
pub mod view;
mod waiting_view;

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
