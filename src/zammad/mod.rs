//! What is left of the built-in Zammad (ADR-0054, #1020, EXT-106): the app runs the add-on `crates/shale-addon-zammad` and nothing of this
//! folder is part of a build any more (`mod zammad` in `main.rs` is `#[cfg(test)]`). It stays for one purpose only: the host-side suite
//! `addon_zammad` runs the sync of this folder against its pretend server to generate the golden files of the byte-for-byte comparison of the
//! notes (`src/addon_zammad/golden/`, written by `addon_zammad::golden::bless_golden_files`), and its real-server cases (`env_tests`) still
//! run against the test stack until the env suite runs the add-on's helper (EXT-109). The folder goes, with `src/addon_zammad/old.rs` and
//! the comparison with it, in the commit that follows the one that writes the golden files.

pub mod account;
pub(crate) mod attachments;
pub(crate) mod body;
pub(crate) mod client;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
pub(crate) mod fake_server;
pub(crate) mod note;
pub(crate) mod people;
pub mod query;
pub mod retention;
pub(crate) mod state;
pub(crate) mod sync;
