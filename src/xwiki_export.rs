//! Export to a stock XWiki (XWIKI-001 to XWIKI-043, [ADR-0062](../docs/decisions/0062-xwiki-export.md), #869): the notes the rules choose are
//! pushed through the REST API in XWiki 2.1 syntax, one space per vault, nothing overwritten that changed in the XWiki, deleted notes only
//! reported.
//!
//! - [`writer`] writes a note as XWiki 2.1 (Markdown is no syntax of a stock XWiki).
//! - [`names`] makes the nested pages of the folders.
//! - [`plan`] works out every page and attachment from the vault, reading only.
//! - [`client`] makes the REST calls through `http_curl.rs`; [`publish`] decides per page and keeps the state.

pub mod client;
pub mod names;
pub mod plan;
pub mod publish;
pub mod writer;

#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod names_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod publish_tests;
#[cfg(test)]
mod writer_tests;
