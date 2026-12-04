//! Zammad tickets as notes (ADR-0054, spec `docs/spec/zammad.md`): the read-only client, the query
//! model, the HTML-to-Markdown converter of article bodies and a pretend server for the tests
//! (phase D of #834); the account, the sync of tickets into notes, their attachments and tags, and
//! the one device that syncs (phase H).

pub mod account;
pub mod account_ui;
pub(crate) mod attachments;
pub(crate) mod body;
pub(crate) mod client;
#[cfg(test)]
mod contact_ui_tests;
pub mod contact_view;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
pub(crate) mod fake_server;
pub mod job;
pub(crate) mod matching;
pub(crate) mod note;
pub(crate) mod people;
pub mod query;
pub mod retention;
pub(crate) mod state;
pub(crate) mod sync;
