//! The details of the devices of drawings, kept once per vault (SHAPE-081 to SHAPE-096, #1736): the types, the rules, the TOML format and the
//! store over a small [`store::Disk`]. It knows no view, editor, drawing format, server, add-on, vault type or lock; the adapter to the vault's
//! safe writes is `device_details_vault`. It uses `std` and `toml` only and is to become a crate of its own.
//!
//! **Only the two ids are built** ([`ids`]: a drawing's labels hold them). The rest is **built for the tests only** until the side panel, its
//! first caller, is added: the one gate below.

mod ids;
pub use ids::{DetailsId, ObjectUrl};

// Code before its caller: nothing but the panel (and the adapter below it) reads or writes details.
#[cfg(test)]
mod device;
#[cfg(test)]
mod format;
#[cfg(test)]
mod model;
#[cfg(test)]
mod sheet;
#[cfg(test)]
mod sheet_tests;
#[cfg(test)]
pub mod store;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use device::{differences, Device};
#[cfg(test)]
use ids::is_hidden_char;
#[cfg(test)]
pub use ids::MAX_TEXT;
#[cfg(test)]
pub use model::*;
#[cfg(test)]
pub use sheet::*;
