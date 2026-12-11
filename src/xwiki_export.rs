//! Export to a stock XWiki (XWIKI-001 to XWIKI-052, [ADR-0062](../docs/decisions/0062-xwiki-export.md), #869): the notes the rules choose are
//! pushed through the REST API in XWiki 2.1 syntax, one space per vault, nothing overwritten that changed in the XWiki, deleted notes only
//! reported.
//!
//! - [`writer`] writes a note as XWiki 2.1 (Markdown is no syntax of a stock XWiki).
//! - [`address`] is the target as names and the split of a pasted page address (pure text).
//! - [`names`] makes the nested pages of the folders.
//! - [`plan`] works out every page and attachment from the vault, reading only.
//! - [`job`] is the check and the push as tasks of the window (Settings → Publishing).
//! - [`note_bar`] is the strip of a note that goes to the XWiki (XWIKI-103 to XWIKI-106); [`update_cookie`] is the one-paste dialog of the session cookie (XWIKI-107 to XWIKI-109).
//! - [`client`] makes the REST calls through `http_curl.rs`; [`publish`] decides per page and keeps the state.

pub mod address;
pub mod client;
mod file_marks;
pub mod job;
pub mod layout;
pub mod login;
pub mod names;
pub(crate) mod note_bar;
pub mod plan;
pub mod publish;
pub mod status;
pub mod update_cookie;
pub mod writer;

#[cfg(test)]
mod address_tests;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod cookie_tests;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod names_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
pub(crate) mod publish_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod writer_tests;
