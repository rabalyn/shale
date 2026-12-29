//! The DokuWiki add-on (ADR-0056, #1147, EXT-143): the one-time import of a DokuWiki as an **importer** (IMP-088 to IMP-098, #866).
//!
//! The host unpacks an archive, checks the folder the person chose and hands it over read-only (EXT-145); this crate reads it and
//! **proposes** notes and files (EXT-146). It writes nothing to the vault and gets no path from the person; the host writes what is
//! proposed, with the consent of the person's choice of the new folder (EXT-147).
//!
//! - [`source`] reads the folder as hostile input (bounded, no link, no path out of the folder).
//! - [`names`] makes note paths, page ids and the relative link targets of DokuWiki.
//! - [`syntax`] and [`inline`] convert the text of a page; a link is a **reference** that the host turns into a link (EXT-147).
//! - [`import`] converts the whole wiki in memory into proposals, [`report`] writes the report note (IMP-097) and the summary.
//! - [`server`] is the helper's side of the protocol; the binary `shale-source-dokuwiki` only serves it on stdio.
//!
//! Depends on `shale-source-protocol` and external crates only (BUILD-056); the only files it reads are the input folder, and the only
//! files it writes are those of its output folder (a guard in `tests/crate_rules.rs` reads the source).

pub mod import;
pub mod inline;
pub mod names;
pub mod report;
pub mod server;
pub mod source;
pub mod syntax;

#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod inline_tests;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod syntax_tests;

/// The add-on's id: the name of its helper `shale-source-dokuwiki`, the key of its data folder.
pub const ID: &str = "dokuwiki";

/// The manifest as shipped (EXT-009, EXT-144): the build puts the file next to the helper, and the host reads it from there. It is
/// also compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");
