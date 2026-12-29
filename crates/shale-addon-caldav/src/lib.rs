//! The CalDAV add-on (ADR-0056, #1023, EXT-197): the calendars and events of a CalDAV server, through the Shale Source Protocol 1.1.
//!
//! It is the second add-on after Zammad and moves what `calendar/dav.rs` held that is not the wire helper (that is
//! `shale_dav`): discovery (`discover.rs`: `.well-known`, principal, home set, calendars), the sync of a calendar with
//! its tags (`sync.rs`: the window of events as items with their versions, the changes since a sync token), and `put` and `delete` with
//! an expected version and the typed answers of EXT-192 (`write.rs`: the check before a write, the settling of a lost `PUT`).
//! Every request goes out as `http/request` to the host (`http.rs`), which adds the account's login for this account's server alone: the
//! add-on sees no password and has no network of its own (EXT-094, EXT-194). The helper binary `shale-source-caldav` only serves the
//! protocol on stdio (`server::serve`, which is the add-on SDK's request loop with CalDAV's methods, #1269, EXT-254); the host's tests run the same
//! library in process.
//!
//! Depends on `shale-source-protocol`, the add-on SDK, the helper crates and external crates only (BUILD-056), and touches no file at all: what it keeps between two
//! syncs is the token the host stores (a guard in `tests/crate_rules.rs` reads the source).

pub mod account;
pub mod discover;
pub mod http;
pub mod server;
pub mod sync;
pub mod write;

#[cfg(any(test, feature = "fake"))]
pub mod fake_host;
#[cfg(any(test, feature = "fake"))]
pub mod fake_server;

/// The add-on's id: the name of its helper `shale-source-caldav` and the key of its settings.
pub const ID: &str = "caldav";

/// The manifest as shipped (EXT-009, EXT-094, EXT-104, EXT-194): the build puts the file next to the helper, and the host reads it from
/// there. It is also compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");
