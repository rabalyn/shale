//! The forge add-on (ADR-0081, #1331, FRG-001): the issues, pull requests, commits and CI state of GitHub, Gitea, Forgejo (and Codeberg) and GitLab accounts, through the
//! Shale Source Protocol 1.3 (feature `forge`, EXT-300 to EXT-304).
//!
//! Every request to a forge goes out as `http/request` to the host, which adds the token for the account's server only: the add-on never sees it and opens no
//! connection of its own (FRG-002, FRG-005). The crate holds the account settings (`account`), one `Backend` per kind of forge (`backend`, `github`; the Gitea family and
//! GitLab follow), the in-memory cache with stale-while-revalidate (`cache`), the prefetch that runs ahead of the person (`prefetch`, `exec`), the cleaning of hostile text
//! (`sanitize`), the index of the followed repositories (`index`, `sync`), the note of Follow (`follow`) and the protocol requests (`engine`, `server`). The helper binary `shale-source-forge` only serves the protocol on stdio (`server::serve`); the host's tests
//! run the same library in process.
//!
//! Depends on `shale-source-protocol`, the add-on SDK `shale-addon-sdk` and external crates only (BUILD-056), and touches no file at all (a guard in `tests/crate_rules.rs`
//! reads the source).

pub mod account;
pub mod act;
pub mod backend;
pub mod cache;
pub mod client;
pub mod clock;
pub mod engine;
pub mod error;
pub mod exec;
pub mod follow;
pub mod gitea;
pub mod github;
pub mod gitlab;
pub mod index;
pub mod job_log;
pub mod net;
pub mod page;
pub mod parse;
pub mod prefetch;
pub mod req;
pub mod sanitize;
pub mod server;
pub mod sync;
pub mod write;

#[cfg(test)]
pub mod fake_gitea;
#[cfg(any(test, feature = "fake"))]
pub mod fake_logs;
#[cfg(any(test, feature = "fake"))]
pub mod fake_net;
#[cfg(any(test, feature = "fake"))]
pub mod fake_server;
#[cfg(test)]
pub mod fake_write;

/// The add-on's id: the name of its helper `shale-source-forge`, the key of its data folder and of its settings.
pub const ID: &str = "forge";

/// The manifest as shipped (EXT-009, EXT-094, EXT-104): the build puts the file next to the helper, and the host reads it from there. It is also compiled in, so a test
/// can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");

#[cfg(test)]
mod big_tests;
#[cfg(test)]
mod fixture_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
pub(crate) mod testkit;
