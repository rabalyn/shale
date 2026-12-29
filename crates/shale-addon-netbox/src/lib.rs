//! The NetBox add-on of Shale (NBX-001, ADR-0085): it answers the host's `link/search` and `link/card` for the NetBox servers of its
//! accounts, read-only. It keeps nothing on disk, holds no HTTP client and never sees a token: every request is a `GET` that the host
//! sends (`http/request`).

pub mod account;
pub mod card;
pub mod check;
pub mod clean;
pub mod custom;
pub mod facts;
pub mod kinds;
pub mod net;
pub mod search;
pub mod server;

/// The add-on's id: the name of its helper `shale-source-netbox` and the key of its settings.
pub const ID: &str = "netbox";

/// The manifest as shipped (EXT-009): the build puts the file next to the helper, and the host reads it from there. It is also
/// compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");

#[cfg(test)]
mod fake_server;
#[cfg(test)]
mod guard_tests;
