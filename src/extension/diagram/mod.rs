//! The host's side of the file-format contribution point for diagrams (#1438, ADR-0083, EXT-340 to EXT-345, EXT-359, EXT-360, EXT-365): the registry of the formats the installed add-ons
//! declare, the sessions of open diagrams over one sandboxed helper per add-on, and what decides that a diagram must be opened again. It has **no window**, and
//! **nothing here writes, moves or deletes a file of the vault** (the bytes of a file are read, kept in memory and copied into the helper's own input folder; the vault file is never handed over).
//! The tab that shows a diagram is written on this API (`src/app/diagram_tab/`, #1438, second half).
//!
//! * [`formats`]: [`Formats`] is the registry (the longest suffix wins, a suffix claimed by two add-ons stays with the first, a helper without the feature `diagrams` has its formats disabled,
//!   and [`Formats::unavailable_for`] answers what the note without the add-on needs, EXT-365).
//! * [`service`]: [`Diagrams`] opens a diagram ([`Diagrams::open`]) and gives a [`Session`]; every call returns a [`Reply`] that the window polls and never blocks.
//! * `worker`: the thread of one add-on, its helper process, its sessions, the restart rule (EXT-360) and the editing: the ops and the checked file (EXT-355, EXT-366). `files`: the folders and the safe reading of what the helper leaves.
//! * `index_run`: [`Diagrams::index`] asks the add-on for the texts and links of many diagrams in the background, in small batches between the calls of the open diagrams, each file copied into a
//!   folder of the run (EXT-363, EXT-471); `index_cache` keeps the answers by the digest of the file and the add-on's id and version and does the first step that hashes only what changed (EXT-472).
//! * `pages`: [`DiagramPages`], the page source of the embeds and the exports (EXT-362): one short session per page, blocking, for a job or an export's thread.
//! * [`reload`]: [`reload::decide`] says from two fingerprints whether an open diagram must be opened again; [`Session::reopen`] does it.
//! * `error`: [`DiagramError`].
//!
//! No add-on is named in this module; the tests use a fake format (`.boxes`) and a helper that speaks the protocol in process.

pub mod error;
mod files;
pub mod formats;
pub mod index_cache;
pub mod index_run;
mod pages;
pub mod reload;
pub mod service;
mod worker;

pub use error::DiagramError;
pub use formats::{root_element, Format, Formats, Match, Unavailable};
pub use index_run::{IndexEvent, IndexFile, IndexJob, IndexOutcome};
pub use pages::{find_page, wanted_pictures, DiagramPages};
pub use reload::{decide, Reload};
pub use service::{Built, Diagrams, Edited, Opened, Opening, PageRead, Reply, Session, Source};

#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod formats_tests;
#[cfg(test)]
mod index_tests;
#[cfg(test)]
mod pages_tests;
#[cfg(test)]
mod reload_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod testkit_boxes;
