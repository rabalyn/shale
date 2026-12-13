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
//! What the window needs to start a source for an account of an add-on (the mapping of `ChatCommand` and `ChatUpdate` to the protocol, the timelines the
//! host builds from the batches, the account commands, the migration, the data usage of the add-on) is built and tested in this folder and is switched on
//! by the lane that removes the cfg sites of the built-in client (EXT-180, L4): until then those parts are built for tests only, per module.

#[cfg(unix)]
pub mod broker;
pub mod hosts;
pub mod inbox;
pub mod index;
pub mod services;
pub mod session;

pub use index::rooms_index_changes;

// Built for tests only until the window starts a source for an account of an add-on (EXT-170, EXT-180, L4): the mapping, the timelines the host builds, the source
// and the backend are tested over a fake chat add-on and are switched on when the cfg sites of the built-in client are removed.
#[cfg(test)]
mod backend;
#[cfg(test)]
pub(crate) mod map;
#[cfg(test)]
mod migrate;
#[cfg(test)]
mod source;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timeline;
