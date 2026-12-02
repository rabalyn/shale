//! Paperless-ngx documents (ADR-0061, spec `docs/spec/dms.md`): the client core of phase 2 (#967): the
//! seam shaped like the Shale Source Protocol, the `curl` client with its version check, title search,
//! download of the archived PDF/A and upload with a duplicate check and task polling. Nothing here
//! reaches the UI before the settings of phase 3 (#968), so the module is built for the tests only until then.
//! The test stack of phase 1 (#966) is `tests/paperless-env/`; its smoke test is `env_tests`.

pub(crate) mod client;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
mod fake_server;
pub(crate) mod seam;
pub(crate) mod transfer;
#[cfg(test)]
mod transfer_tests;
