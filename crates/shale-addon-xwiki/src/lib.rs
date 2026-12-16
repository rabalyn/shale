//! The XWiki add-on (ADR-0056 decision 14.10, ADR-0062, #1146, EXT-141): the push of the notes to a stock XWiki as a **sink**. The host chooses the notes with the
//! publishing rules, parses them with Shale's own Markdown dialect into a document tree (EXT-149) and hands over a plan; this crate names the pages, writes each
//! tree as XWiki 2.1 and sends it through the REST API, with every request going through the host, which adds the login and sends it to the one address the
//! person typed. Nothing is overwritten that changed in the XWiki, deleted notes are only reported, and **no page is ever deleted** (EXT-142).
//!
//! - [`writer`] writes a note's tree as XWiki 2.1 (the crate carries no Markdown parser), [`layout`] the five office layouts around it.
//! - [`names`] makes the nested pages of the folders, [`address`] is the target as names and the split of a pasted page address (pure text).
//! - [`config`] reads the sink's settings, [`plan`] works out every page and attachment from the plan entries, reading only.
//! - [`client`] makes the REST calls as `http/request`s of the host (and the browser's form posts of the one-version save); [`one_version`] saves a page and its
//!   files as one version (XWIKI-172, [`multipart`] makes the upload body, [`moment`] reads a page's date); [`push`] decides per page and keeps the state, [`status`] the states of the notes for the
//!   file list, [`export`] writes the pages as files (the mode `files`), [`result`] says how it ended.
//! - [`sink`] is the two requests of the sink point, [`server`] the helper's side of the protocol on the add-on SDK (`shale-addon-sdk`: the request loop, the
//!   host calls, the retry waits); the binary `shale-source-xwiki` only serves it on stdio.
//!
//! Depends on `shale-source-protocol`, the add-on SDK and external crates only (BUILD-056, EXT-250); the only files it touches are those of [`files`] (a guard in
//! `tests/crate_rules.rs` reads the source).

pub mod address;
pub mod client;
pub mod config;
pub mod export;
#[cfg(any(test, feature = "fake"))]
pub mod fake_host;
pub mod files;
pub mod layout;
pub mod moment;
pub mod multipart;
pub mod names;
pub mod one_version;
pub mod overwrite;
pub mod plan;
pub mod push;
pub mod result;
pub mod review;
pub mod sent_before;
pub mod server;
pub mod sink;
pub mod status;
pub mod writer;
pub mod xml;

#[cfg(test)]
mod address_tests;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod held_tests;
#[cfg(test)]
mod names_tests;
#[cfg(test)]
mod one_version_tests;
#[cfg(test)]
mod overwrite_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod push_tests;
#[cfg(test)]
mod sent_before_tests;
#[cfg(test)]
mod writer_tests;

/// The add-on's id: the name of its helper `shale-source-xwiki`, the key of its data folder and of its settings.
pub const ID: &str = "xwiki";

/// The manifest as shipped (EXT-009, EXT-141): the build puts the file next to the helper, and the host reads it from there. It is also compiled in, so a
/// test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");
