//! Contact groups (#1314, PPL-039 to PPL-046). A group is a note in an address book (`type: group` or a `members` list of
//! links to person notes); a note holds a group's people as a **group block**, a callout `> [!group] [[Team A]]` with one
//! `> - [[Person]]` line each. When the group's members or a member's own note really change, the blocks of the notes that
//! link to the group are marked: removed, added, changed (plain Markdown with the word and the date).
//!
//! Everything that decides is a pure function on text and small structs, tested alone: [`model`] (what a group is, who is in
//! it, the index of the groups of a person), [`block`] (finding and writing the blocks), [`markers`] (the three markers),
//! [`change`] (what really changed in a save, PPL-044), [`update`] (the blocks of one note after a change, and the run of
//! many notes), [`insert`] (the text of an inserted group), [`seen`] (what this device last knew of each person and group note, so that a
//! change from a sync, another program or an add-on is found, PPL-047 to PPL-056). The window's part is `app/group_update.rs`,
//! `app/group_seen.rs` and `app/template_people.rs`: the save hook, the background jobs, the buffers of open notes and the questions.

pub mod block;
pub mod change;
pub mod insert;
pub mod markers;
pub mod model;
pub mod seen;
pub mod update;

pub use change::Change;
pub use model::{is_group, is_second_copy};

#[cfg(test)]
mod groups_tests;
#[cfg(test)]
mod ui_tests;
