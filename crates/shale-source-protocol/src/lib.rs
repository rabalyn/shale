//! The Shale Source Protocol (SSP, ADR-0056): JSON-RPC 2.0, one JSON object per line, between Shale (the host)
//! and an extension (a helper executable `shale-source-<id>`).
//!
//! * [`framing`] reads and writes the lines (EXT-003).
//! * [`v1`] is the frozen snapshot of the messages and the data model of protocol major 1 (EXT-006); the crate root
//!   re-exports the current major, so `shale_source_protocol::Item` is `v1::Item` until a `v2` exists.
//! * [`transport`] carries the lines over any `Read + Write`, and over an in-process pipe (EXT-008).
//! * [`validate`] checks what the host receives, because every incoming message is untrusted input (EXT-005).
//! * [`people`] tells an address that is no person (EXT-114).
//! * [`tzrule`] is the POSIX TZ rule that carries a time zone on the wire (EXT-099).
//! * [`ical`] reads, writes and expands iCalendar (EXT-190); [`dav`] reads and builds the XML of WebDAV, CalDAV and CardDAV
//!   (EXT-191). Both are pure: no network, no file, no state but the zone service that the program hands in.
//! * [`testing`] holds a fake host and a fake source (EXT-008).
//!
//! Depends on `serde`, `serde_json` and `roxmltree` (the XML of [`dav`]) only; it must stay free of Shale's own code. It does no I/O (EXT-076): a guard test scans its source.

pub mod dav;
mod dav_xml;
pub mod framing;
pub mod ical;
pub mod people;
pub mod testing;
pub mod transport;
pub mod tzrule;
pub mod v1;
pub mod validate;

/// The current major of the protocol (EXT-006).
pub use v1::*;

#[cfg(test)]
mod dav_tests;
#[cfg(test)]
mod ical_tests;
#[cfg(test)]
mod no_io_tests;
