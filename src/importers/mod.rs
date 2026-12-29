//! The importer contribution point on the host's side (EXT-143 to EXT-148, #1147): an add-on may declare `[[importers]]`, and the
//! host draws their entries and runs them. An importer reads **a source the person picks** once and proposes notes and files for a
//! **new folder** of the vault; the host does everything else, with no name of any add-on in this code.
//!
//! * [`catalog`]: the importers of the installed add-ons, by key (`<addon-id>/<id>`) or `cli_alias` (EXT-144).
//! * [`input`]: the person's choice is checked, and an archive unpacked, by the host's one checked reader, before the helper starts
//!   (EXT-145, IMP-089, SEC-062).
//! * [`run`]: the helper in its sandbox over the protocol: `importer/run`, the pages of `importer/entries`, progress and cancel; every
//!   proposal is checked against the limits (EXT-146).
//! * [`inert`]: the text a helper proposes is made inert, with the one narrow exception of five HTML tags (EXT-147, SEC-041).
//! * [`refs`]: the references of a text (`{{note:…}}`, `{{file:…}}`) become the links of the vault, made by the host once the names
//!   are chosen (EXT-147).
//! * [`write`]: the notes and files are named, placed and written all at once or not at all (EXT-147, IMP-098, IMP-094).
//! * [`start`]: the one way an import is started: the menu, the dialog and the command line all call it (EXT-144).
//!
//! The consent is the person's choice of the new folder for that one run (EXT-147): nothing is stored, no grant dialog appears.

pub mod catalog;
pub mod dialog;
pub mod inert;
pub mod input;
pub mod refs;
pub mod run;
pub mod start;
pub mod write;

#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod inert_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod write_tests;
