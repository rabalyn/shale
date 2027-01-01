//! The sink contribution point of the add-on API (#1146, EXT-132 to EXT-142, ADR-0056 decision 14.10): an add-on that sends a chosen set of
//! the vault's notes and files somewhere else (the XWiki export; git sync and the site publish later). Nothing here knows an add-on: the host
//! builds the plan with its own rules, hands the helper entries and copies content when it asks, takes back what it leaves, and never gives it
//! a vault file or a credential.
//!
//! * [`choose`]: the plan from the vault: the notes the publishing rules choose, the files they show, the diagrams the host draws (EXT-134);
//! * [`settings`]: the settings of a sink in the vault, `sinks.<addon-id>.<sink-id>` (EXT-132);
//! * [`footnotes`]: the notice about the footnotes a sink leaves out (a definition nobody uses, a footnote mark inside a footnote, ADDON-045);
//! * [`homes`]: the home folders of a sink, one or several, where its manifest's `home_keys` says (EXT-152);
//! * [`confirmed`]: the links confirmed as plain text once, device-local (XWIKI-181);
//! * [`links`]: the notes a note links to, sorted for the window before a push, and the one function that marks a note (XWIKI-180, XWIKI-182);
//! * [`review_window`]: the state of that window as a type with no drawing in it (XWIKI-179 to XWIKI-184);
//! * [`outside`]: the notes with the sink's property outside every home, by key and hash (EXT-156);
//! * [`held_names`]: the names of held-back files that a sent note still holds in a property, in HTML or in a note sent whole, said in the result (ADDON-046);
//! * [`doc_cache`]: the trees of notes kept between two plans, so the marks of the file list build only what changed;
//! * [`new_note`]: the note property of a sink on the notes made or moved into its home folder (XWIKI-148);
//! * [`plan`]: the plan of a run: entries with their hashes (cached by size and modified time), the limits, the pages of 500 (EXT-134);
//! * [`shown`]: which lines of a result the page draws and what it says of the rest: errors first, the rest counted by level (EXT-203);
//! * [`spool`]: the run's input folder, filled one entry at a time by `sink/open` and removed when the run ends (EXT-134);
//! * [`writeback`]: what a helper leaves in its output folder, `state.json` and `status.json`, checked and kept per vault (EXT-138).

pub mod choose;
pub mod confirmed;
pub mod doc_cache;
pub mod footnotes;
mod held_names;
pub mod homes;
pub mod links;
mod missing;
pub mod new_note;
pub mod outside;
pub mod plan;
pub mod review_window;
pub mod settings;
pub mod shown;
pub mod spool;
pub mod stripped;
pub mod writeback;

#[cfg(test)]
mod choose_tests;
#[cfg(test)]
mod confirmed_tests;
#[cfg(test)]
mod footnotes_tests;
#[cfg(test)]
mod held_names_tests;
#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod missing_tests;
#[cfg(test)]
mod new_note_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod private_files_tests;
#[cfg(test)]
mod review_window_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod shown_tests;
#[cfg(test)]
mod spool_tests;
#[cfg(test)]
mod stripped_tests;
#[cfg(test)]
mod writeback_tests;
