//! The Zammad add-on (ADR-0054, ADR-0056, #1020, EXT-106): Zammad tickets as notes, through the Shale Source Protocol 1.1.
//!
//! It is the first add-on and the model of the others. It holds the Zammad client (every request goes out as `http/request`
//! to the host, which adds the token: the add-on never sees it, EXT-094), the query model, the owned parts of a ticket note and the contact notes of its people as a
//! **layout proposal** (EXT-095, EXT-096: the keys, the title, the sections with their unconverted bodies, the files as lazy
//! requests; the merge with the person's note, the fingerprint, the conversion of HTML and the writing of files are the host's),
//! the sync with its cursors kept by the host (`device/state`, EXT-485), the decision half of the retention (EXT-102) and the
//! manifest (`manifest.toml`, shipped next to the helper). The helper binary `shale-source-zammad` only serves the protocol on
//! stdio (`server::serve`); the host's tests run the same library in process.
//!
//! Depends on `shale-source-protocol`, the add-on SDK `shale-addon-sdk` (the request loop and the host trait, EXT-250, EXT-254), the
//! domain helper crates and external crates only (BUILD-056), and touches no file at all: its state
//! is kept by the host (`state.rs`, EXT-102, EXT-485: a guard in `tests/crate_rules.rs` reads the source).

pub mod account;
pub mod attachments;
pub mod client;
pub mod clock;
pub mod names;
pub mod note;
pub mod people;
pub mod query;
pub mod retention;
pub mod server;
pub mod state;
pub mod state_type;
pub mod sync;

#[cfg(any(test, feature = "fake"))]
pub mod fake_host;
#[cfg(any(test, feature = "fake"))]
pub mod fake_server;

/// The add-on's id: the name of its helper `shale-source-zammad`, the key of its data folder and of its settings.
pub const ID: &str = "zammad";

/// The manifest as shipped (EXT-009, EXT-094, EXT-095, EXT-104): the build puts the file next to the helper, and the host reads
/// it from there. It is also compiled in, so a test can read what the helper is built with.
pub const MANIFEST: &str = include_str!("../manifest.toml");
