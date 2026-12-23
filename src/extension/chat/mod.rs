//! The host side of a chat add-on (#1021, ADR-0072; EXT-170 to EXT-177, EXT-184): everything the host does so that `src/chat/` (the views, the composer, the
//! archive, the notifications, all of which stay core and unchanged, EXT-161) works with a chat backend that is an add-on and not a client linked into
//! `shale`.
//!
//! * [`inbox`]: where the chat notifications of an add-on wait for the source of their account; `app::wired` fills it from what the host drained.
//! * [`index`]: the room list in the host's index, so a room is found while the helper is stopped and no message text is kept (EXT-177).
//! * [`broker`]: the launcher that starts a chat helper behind the connection broker with the grant of its accounts' hosts (EXT-173).
//! * [`services`]: the chat features the host offers an add-on, the session secret handed to its own add-on only, and the requests `account/session` and
//!   `net/allow` (EXT-171, EXT-172); [`session`] is the keyring side of the session and [`hosts`] the run-time list of hosts of an account.
//!
//! * [`link`]: the [`ChatLink`](source::ChatLink) the window gives a source and a backend over `AddonsApp` (requests from any thread, the helper started and stopped on the
//!   window's thread, EXT-170, EXT-172); [`backend`], [`source`], [`map`] and [`timeline`] are the window's side of the protocol (the account commands, the source of an
//!   account, the mapping both ways, the timelines the host builds from the batches); [`usage`] and [`redirects`] are what Data usage and the question about a redirect
//!   know of the add-on's folder, read from its `accounts.json` ([`accounts_file`]).
//!
//! **Switched on (EXT-180, L4):** the window starts the Matrix add-on through [`start`], which first runs [`migrate`] (the move of an existing install, EXT-174: once, by
//! rename, safe to repeat) and no client is linked into `shale` on Linux.

#[cfg(unix)]
pub mod broker;
pub mod cli;
pub mod hosts;
pub mod inbox;
pub mod index;
#[cfg(any(test, windows))]
pub mod inproc;
pub mod link;
pub mod services;
pub mod session;

pub mod accounts_file;
pub mod redirects;
pub mod rooms_parts;
pub mod usage;

mod backend;
#[cfg(all(test, target_os = "linux"))]
mod env_tests;
pub(crate) mod map;
pub(crate) mod migrate;
#[cfg(test)]
mod rooms_parts_tests;
#[cfg(test)]
mod session_real_tests;
mod source;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
mod timeline;

pub use index::rooms_index_changes;
pub use link::{accounts_root, start};
pub(crate) use source::ChatLink;

/// The id of the Matrix add-on (the one chat add-on that is handed its own session, EXT-171).
pub const MATRIX: &str = "matrix";
