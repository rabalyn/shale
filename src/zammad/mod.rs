//! Zammad tickets as notes (ADR-0054, spec `docs/spec/zammad.md`). Phase D of #834: the read-only
//! client, the query model, the HTML-to-Markdown converter of article bodies and a pretend server for
//! the tests. The account settings, the sync and the notes come in later phases; until then the
//! module is built for tests only (see `main.rs`).

pub(crate) mod body;
pub(crate) mod client;
mod env_tests;
pub(crate) mod fake_server;
pub(crate) mod query;
