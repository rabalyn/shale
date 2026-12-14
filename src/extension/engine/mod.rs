//! The host's side of the engine contribution point (#1026, ADR-0073, EXT-220 to EXT-229): a compile service of an add-on, which the host calls with a prepared read-only
//! input folder and which answers with one file. The module is made of:
//!
//! * [`catalog`]: the engines the installed add-ons declare in `[[engines]]` (EXT-220), found by the kind of input they accept, with the reason when there is none to use
//!   (EXT-227) and the check that a started helper speaks the feature `engines` (EXT-221).
//! * [`folder`]: the read-only input folder of one compile, made of hard links of the host's own files, in the layout the Typst helper reads, and the sandbox of the helper
//!   (EXT-223, EXT-224);
//! * [`programs`]: the confined starter of the TeX programs for an engine that runs in process (EXT-271), which the in-process launcher gives the LaTeX add-on on Windows and macOS (EXT-279);
//! * [`run`]: the run of one `engine/check` or `engine/compile`: the helper started, waited for with a clock a test controls, ended at its wall limit, and its result checked
//!   before it is taken (EXT-221, EXT-225, EXT-226);
//! * [`call`]: the calls the rest of Shale makes: [`call::ticket`] picks an installed add-on's engine and makes the folder and the launcher, [`call::Ticket::compile`] turns the filled
//!   folder into a checked PDF, [`call::check_job`] asks the engine for its version and fonts.
//! * [`templates`]: the build of a template set by a `latex` engine (`templates/build`, EXT-273): the archive in the input folder, the proposed set in the output folder, and the host's check
//!   of it before it is placed (EXT-274).
//! * [`state`]: what the page of an add-on keeps of the check of its engine (EXT-221).
//!
//! The messages (the manifest table, `engine/check`, `engine/compile` and `engine/result`) are the protocol crate's, in `shale_source_protocol` (`v1/engine.rs`).

pub mod call;
pub mod catalog;
pub mod folder;
// (live where the in-process launcher hands it to the LaTeX add-on: Windows and macOS, EXT-279; elsewhere only for its tests)
#[cfg(any(windows, target_os = "macos", all(test, unix)))]
pub mod programs;
pub mod run;
pub mod state;
pub mod templates;

#[cfg(test)]
mod call_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(all(test, target_os = "linux"))]
mod confinement_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(all(test, unix))]
mod programs_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
pub(crate) mod templates_tests;
#[cfg(test)]
pub(crate) mod testkit;
