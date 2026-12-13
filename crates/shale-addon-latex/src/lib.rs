//! The LaTeX add-on (ADR-0073, #1239, EXT-267, EXT-268, EXT-276, EXT-277): LuaLaTeX and biber of the user's TeX Live as an **engine**, a compile service.
//!
//! The host writes `main.tex` (its writer stays in core), the pictures, the font files and a template set's folders into a read-only input folder
//! (EXT-276), and gives the helper an output folder and a scratch folder; this crate compiles the document there, as often as the log asks for it, and
//! answers with the diagnostics of the log (EXT-222, EXT-268). The same helper builds a template set from an archive the host fetched (`templates/build`, EXT-273), because it has no network and the host must not parse archives. The programs come from the one folder the request names (`tex_bin`), and the host ends the
//! process at the time limit (EXT-225).
//!
//! - [`folder`] stages the input folder into the scratch folder and makes the search paths of TeX.
//! - [`confine`] is what the programs may use: the private font cache, the environment, the bibliographies biber may read.
//! - [`log`] turns the log of LuaLaTeX and the output of biber into problems.
//! - [`compile`] is the run loop and the answer.
//! - [`runner`] is the only module that starts a program; everything else asks the `Programs` trait of the protocol crate.
//! - [`unpack`] reads an archive of templates (hostile input: zip and tar.gz, with every refusal) and [`templates`] builds a template set from it, with docstrip (EXT-273).
//! - [`server`] is the helper's side of the protocol; the binary `shale-source-latex` only serves it on stdio.
//!
//! Depends on `shale-source-protocol`, the SDK and external crates only (BUILD-056); a guard in `tests/crate_rules.rs` reads the source.

pub mod compile;
pub mod confine;
pub mod folder;
pub mod log;
pub mod runner;
pub mod server;
pub mod templates;
pub mod unpack;

#[cfg(test)]
mod compile_tests;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
mod fake_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod log_tests;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod templates_tests;
#[cfg(test)]
mod unpack_tests;

/// The add-on's id: the name of its helper `shale-source-latex`, the key of its data folder.
pub const ID: &str = "latex";

/// The id of the engine the add-on declares (EXT-220).
pub const ENGINE: &str = "latex";

/// The manifest as shipped (EXT-009, EXT-220): the build puts the file next to the helper, and the host reads it from there. It is also compiled in, so
/// a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");
