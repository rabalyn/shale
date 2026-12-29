//! The Shale Source Protocol (SSP, ADR-0056): JSON-RPC 2.0, one JSON object per line, between Shale (the host)
//! and an extension (a helper executable `shale-source-<id>`).
//!
//! * [`framing`] reads and writes the lines (EXT-003).
//! * [`account_command`] is the name of a command of the accounts of the chat, one value for the add-on and the host (#1464).
//! * [`v1`] is the frozen snapshot of the messages and the data model of protocol major 1 (EXT-006); the crate root
//!   re-exports the current major, so `shale_source_protocol::Item` is `v1::Item` until a `v2` exists.
//! * [`transport`] carries the lines over any `Read + Write`, and over an in-process pipe (EXT-008).
//! * [`validate`] checks what the host receives, because every incoming message is untrusted input (EXT-005).
//! * [`testing`] holds a fake host and a fake source (EXT-008).
//! * [`words`] splits the text of a search into words and compares them (EXT-520).
//!
//! The domain helpers that used to live here are crates of their own (EXT-253, ADR-0077 decision 3): `shale-tzrule` (the POSIX
//! TZ rule that carries a time zone on the wire, EXT-099), `shale-ical` (EXT-190), `shale-dav` (EXT-191) and `shale-people` (EXT-114).
//!
//! Depends on `serde`, `serde_json`, `zeroize` (the text of a `ChatSecret`) and `shale-tzrule` (a leaf: `validate` checks the zone
//! rule of a sync with it) only; it must stay free of the rest of Shale's own code. It does no I/O (EXT-076): a guard test scans its source.

pub mod account_command;
pub mod framing;
pub mod scrub;
pub mod testing;
pub mod transport;
pub mod v1;
pub mod validate;
pub mod words;

/// The current major of the protocol (EXT-006).
pub use v1::*;

pub use account_command::AccountCommand;

#[cfg(test)]
mod no_io_tests;
