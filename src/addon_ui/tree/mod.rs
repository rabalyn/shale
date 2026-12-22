//! The tree view of a family that declares a `view` (EXT-121, EXT-122): account, group, year, month, item. The model has no egui in it:
//!
//! * [`item`]: one note of the tree, read from its front matter once per changed note, and the age of a date.
//! * [`model`]: the tree built from a list of items (a filter later passes fewer), with the counts of every branch.
//! * [`folds`]: which branches the person folded or opened, kept in the vault's state.
//! * [`flat`]: the visible rows of the tree, and the keyboard moves on them.
//! * [`draw`]: the rows in view, the focus and the scroll.

pub mod draw;
pub use crate::tree_kit::{flat, folds};
pub mod item;
pub mod model;

#[cfg(test)]
mod tests;
