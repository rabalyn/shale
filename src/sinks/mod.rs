//! The sink contribution point of the add-on API (#1146, EXT-132 to EXT-142, ADR-0056 decision 14.10): an add-on that sends a chosen set of
//! the vault's notes and files somewhere else (the XWiki export; git sync and the site publish later). Nothing here knows an add-on: the host
//! builds the plan with its own rules, hands the helper entries and copies content when it asks, takes back what it leaves, and never gives it
//! a vault file or a credential.
//!
//! * [`plan`]: the plan of a run: entries with their hashes (cached by size and modified time), the limits, the pages of 500 (EXT-134);
//! * [`spool`]: the run's input folder, filled one entry at a time by `sink/open` and removed when the run ends (EXT-134);
//! * [`writeback`]: what a helper leaves in its output folder, `state.json` and `status.json`, checked and kept per vault (EXT-138).

pub mod plan;
pub mod spool;
pub mod writeback;

#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod spool_tests;
#[cfg(test)]
mod writeback_tests;
