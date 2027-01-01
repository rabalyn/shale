//! The add-on SDK (#1269, ADR-0077, EXT-250 to EXT-252): the add-on side of the Shale Source Protocol, written once.
//!
//! * [`serve`] is the request loop and the dispatch on one wire (stdio in production, an in-process pipe in tests): the `ssp/hello`
//!   exchange and the feature negotiation (EXT-004), `ssp/ping`, `tasks/cancel`, the error for an unknown method, and the framing
//!   rules (EXT-003: a line that cannot be read is skipped). An add-on implements [`Addon`] and answers only its own methods.
//! * [`threaded`] is the same for an add-on whose requests run on threads of their own (a chat client, a compiler).
//! * [`host`] is the [`Host`] trait (`call`, `notify`, `cancelled`, `wait`) the add-on's logic is written against, and typed wrappers
//!   for the methods an add-on calls (`http/request`, `net/connect`, `net/allow`, the keyring's `account/session`, `progress`, the vault).
//! * [`large`] reads a big answer the host kept (`http-read`, EXT-110) and checks it.
//! * [`retry`] is the retry wait with its attempt count; cancellation is [`Host::cancelled`] and the registry of [`serve::Conn`].
//! * [`manifest`] builds a manifest the host's check accepts, and [`hello`] builds the add-on's `ssp/hello`.
//! * [`texts`] builds the texts for the person: a key with values, a common word or content (EXT-577 to EXT-582).
//! * `testing` (feature `testing`) is the one fake host; `conformance` (the same feature) is the kit every add-on runs (EXT-252); `texts_check` (the same feature) checks an
//!   add-on's language files against its code and manifest (EXT-583).
//!
//! **The boundary (EXT-250).** The SDK is compiled into each add-on's own helper, never loaded at run time. It speaks only the add-on's
//! half of the protocol: no file, no socket, no process, no environment, only the stdio the helper was started with. It holds no secret
//! and no host power, and the host never depends on it. It depends on `shale-source-protocol`, `serde`, `serde_json`, `base64` and `sha2`
//! only; a guard test (`boundary_tests.rs`) checks both.

pub mod error;
pub mod hello;
pub mod host;
pub mod large;
mod long;
pub mod manifest;
pub mod retry;
pub mod serve;
pub mod texts;
pub mod threaded;

#[cfg(any(test, feature = "testing"))]
pub mod conformance;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(any(test, feature = "testing"))]
pub mod texts_check;

pub use host::{Host, HostCalls};
pub use serve::{serve, serve_stdio, Addon, Conn, Session, Wire};

#[cfg(test)]
mod boundary_tests;
#[cfg(test)]
mod example;
#[cfg(test)]
mod large_tests;
#[cfg(test)]
mod long_tests;
#[cfg(test)]
mod serve_tests;
