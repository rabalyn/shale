//! The person's own text in notes that add-ons, imports and the chat archive write (OWN-001 to OWN-024, ADR-0080, #1396): the pure part.
//! Text in, text out: no file, no vault, no caller yet. Lane 1 of the work; the layout notes, the chat archive, the whole-note proposals,
//! the importers and the sync follow in their own lanes and call these functions.
//!
//! * [`canon`]: the canonical text of a part and its check value (OWN-004).
//! * [`line`]: the hidden check line at the end of a note (OWN-003) and the three-way merge of two such lines (OWN-025).
//! * [`blocks`]: the markers of the person's version, how they pair, how text is made safe (OWN-006, OWN-007).
//! * [`parts`]: the three-way update of one part, text the person added, unknown state, deletion (OWN-009, OWN-017, OWN-026).
//! * [`merge`]: the merge of two versions of a note, text and line, for the sync (OWN-025).
//! * [`kinds`]: the parts of a whole note and of an imported note, which the host reads without an add-on (OWN-013).
//! * [`rebase`]: the check values after a rewrite by the host that is no edit (OWN-013).
//! * [`output`]: a note for an export: no line, no marker, no block (OWN-020); every export reads its notes through it (`markdown::export_prep`, `sink_doc`, `sinks`).
//!
//! Lane 2 (the layout notes) calls the check line, the blocks, the three-way update and the settling of the entries. What no caller has yet stays
//! for the tests only: `line::merge_lines`; the rebase is called by `note_rules::rewritten`, the merge of two notes by the sync (`merge`).

pub mod blocks;
pub mod canon;
pub mod kinds;
pub mod line;
pub mod merge;
pub mod output;
pub mod parts;
pub mod rebase;

#[cfg(test)]
mod random_tests;
