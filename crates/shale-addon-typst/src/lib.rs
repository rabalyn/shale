//! The Typst add-on (ADR-0073, #1026, EXT-220 to EXT-226): the Typst compiler as an **engine**, a compile service.
//!
//! The host writes `main.typ` (its writer stays in core), the pictures, the checked packages and the chosen fonts into a read-only input
//! folder (EXT-223); this crate compiles it to one PDF in an output folder and answers with the diagnostics (EXT-222). It is a pure
//! function: no vault, no Markdown, no network, no credential, no program. The host ends the process at the time limit (EXT-225).
//!
//! - [`folder`] reads the input folder as hostile input: plain names only, no link, nothing outside it, bounded.
//! - [`fonts`] holds the fonts every compile has (the bundled ones, shared with the core's files in `assets/fonts/`) and reads `fonts/`.
//! - [`world`] is the Typst `World` over the folder, with the deadline and the cancel flag.
//! - [`compile`] runs one compile under the limits of the run and writes `out.pdf`.
//! - [`server`] is the helper's side of the protocol; the binary `shale-source-typst` only serves it on stdio.
//!
//! Depends on `shale-source-protocol` and external crates only (BUILD-056); the only files it reads are those of the input folder, and
//! the only file it writes is `out.pdf` in its output folder (a guard in `tests/crate_rules.rs` reads the source).

pub mod compile;
pub mod folder;
pub mod fonts;
pub mod server;
pub mod world;

#[cfg(test)]
mod compile_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod server_tests;

/// The add-on's id: the name of its helper `shale-source-typst`, the key of its data folder.
pub const ID: &str = "typst";

/// The id of the engine the add-on declares (EXT-220).
pub const ENGINE: &str = "typst";

/// The version `engine/check` reports: the compiler's, as the `typst` dependency says (a guard in `tests/crate_rules.rs` keeps the two equal).
pub const COMPILER_VERSION: &str = "0.15";

/// The manifest as shipped (EXT-009, EXT-220): the build puts the file next to the helper, and the host reads it from there. It is
/// also compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");
