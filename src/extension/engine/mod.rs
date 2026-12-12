//! The host's side of the engine contribution point (#1026, ADR-0073, EXT-220 to EXT-229): a compile service of an add-on, which the host calls with a prepared read-only
//! input folder and which answers with one file. The module is made of:
//!
//! * [`catalog`]: the engines the installed add-ons declare in `[[engines]]` (EXT-220), found by the kind of input they accept, with the reason when there is none to use
//!   (EXT-227) and the check that a started helper speaks the feature `engines` (EXT-221).
//! * [`folder`]: the read-only input folder of one compile, made of hard links of the host's own files, in the layout the Typst helper reads, and the sandbox of the helper
//!   (EXT-223, EXT-224);
//! * [`run`]: the run of one `engine/check` or `engine/compile`: the helper started, waited for with a clock a test controls, ended at its wall limit, and its result checked
//!   before it is taken (EXT-221, EXT-225, EXT-226);
//! * [`call`]: the one call the rest of Shale makes, [`call::compile`], from an installed add-on's engine to a checked PDF.
//!
//! The messages (the manifest table, `engine/check`, `engine/compile` and `engine/result`) are the protocol crate's, in `shale_source_protocol` (`v1/engine.rs`).

pub mod call;
pub mod catalog;
pub mod folder;
pub mod run;

#[cfg(test)]
mod call_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
pub(crate) mod testkit;
