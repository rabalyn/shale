//! The KitchenOwl add-on of Shale (KOW-012, ADR-0091): it answers the host's `lists/overview`, `lists/read`, `lists/look` and
//! `lists/write` for the KitchenOwl servers of its accounts. It keeps nothing on disk, holds no HTTP client and never sees a token:
//! every request is one that the host sends (`http/request`), and every one is a `GET`, but for the one request of `lists/write`
//! (KOW-024).

pub mod account;
pub mod amount;
pub mod call;
pub mod check;
pub mod clean;
pub mod lists;
pub mod matching;
pub mod net;
pub mod read;
pub mod server;
pub mod version;
pub mod wire;
pub mod write;

/// The add-on's id: the name of its helper `shale-source-kitchenowl` and the key of its settings.
pub const ID: &str = "kitchenowl";

/// The manifest as shipped (EXT-009): the build puts the file next to the helper, and the host reads it from there. It is also
/// compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");

#[cfg(test)]
mod fake_server;
#[cfg(test)]
mod guard_tests;
