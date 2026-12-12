//! The host's side of the engine contribution point (#1026, ADR-0073, EXT-220 to EXT-229): a compile service of an add-on, which the host calls with a prepared read-only
//! input folder and which answers with one file. The module is built up in steps; so far:
//!
//! * [`catalog`]: the engines the installed add-ons declare in `[[engines]]` (EXT-220), found by the kind of input they accept, with the reason when there is none to use
//!   (EXT-227) and the check that a started helper speaks the feature `engines` (EXT-221).
//!
//! The messages (the manifest table, `engine/check`, `engine/compile` and `engine/result`) are the protocol crate's, in `shale_source_protocol` (`v1/engine.rs`).

pub mod catalog;

#[cfg(test)]
mod catalog_tests;
