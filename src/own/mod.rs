//! The person's own text in notes that add-ons, imports and the chat archive write (OWN-001 to OWN-024, ADR-0080, #1396): the pure part.
//! Text in, text out: no file, no vault, no caller yet. Lane 1 of the work; the layout notes, the chat archive, the whole-note proposals,
//! the importers and the sync follow in their own lanes and call these functions.
//!
//! * [`canon`]: the canonical text of a part and its check value (OWN-004).
//! * [`line`]: the hidden check line at the end of a note (OWN-003) and the three-way merge of two such lines (OWN-025).
//! * [`blocks`]: the markers of the person's version, how they pair, how text is made safe (OWN-006, OWN-007).
//! * [`parts`]: the three-way update of one part, text the person added, unknown state, deletion (OWN-009, OWN-017, OWN-026).
//! * [`rebase`]: the check values after a rewrite by the host that is no edit (OWN-013).
//! * [`output`]: a note for an export: no line, no marker, no block (OWN-020).
//!
//! Lane 2 (the layout notes) calls the check line, the blocks, the three-way update and the settling of the entries. What no caller has yet stays
//! for the tests only: the deletion and the output (lane 3 and the exports), the rebase (the host's rewrites), the merge of two lines (lane 6).

pub mod blocks;
pub mod canon;
pub mod line;
#[cfg(test)]
pub mod output;
pub mod parts;
#[cfg(test)]
pub mod rebase;

#[cfg(test)]
mod random_tests;
