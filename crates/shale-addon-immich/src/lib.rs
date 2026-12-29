//! The Immich add-on of Shale (IMM-001, ADR-0085): it answers the host's `link/search`, `link/card` and `link/file` for the Immich
//! servers of its accounts, read-only. It keeps nothing on disk, holds no HTTP client and never sees a key: every request is one that
//! the host sends (`http/request`), a `GET` or one of the two searches.

pub mod account;
pub mod asset;
pub mod card;
pub mod check;
pub mod clean;
pub mod file;
pub mod net;
pub mod search;
pub mod server;

/// The add-on's id: the name of its helper `shale-source-immich` and the key of its settings.
pub const ID: &str = "immich";

/// The manifest as shipped (EXT-009): the build puts the file next to the helper, and the host reads it from there. It is also
/// compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");

#[cfg(test)]
mod fake_server;
#[cfg(test)]
mod guard_tests;
