//! The filters of a tree view (EXT-124, #1067): a Filter menu button and chips above the tree, no query language. Different filters are
//! combined with AND, several values of one filter with OR; the words box still filters by title.
//!
//! * [`model`]: no egui. The chips, how an item passes them, how the notes are read for the declared filters, the lists of values.
//! * [`storage`]: the chips of a view in the vault's `state.json`, read leniently.
//! * [`draw`]: the row above the tree, the chips, the menu, and what the window keeps between frames.

pub mod draw;
pub mod model;
pub mod storage;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ui_tests;
