//! Paperless-ngx documents (ADR-0061, spec `docs/spec/dms.md`): the client core of phase 2 (#967): the
//! seam shaped like the Shale Source Protocol, the `curl` client with its version check, title search,
//! download of the archived PDF/A and upload with a duplicate check and task polling. Nothing here
//! reaches the UI before the settings of phase 3 (#968): the settings (`settings`, `form`) are the first caller.
//! The `[[d ` completion of phase 4 (#969) is `completion`, drawn by `link_assist`.
//! The test stack of phase 1 (#966) is `tests/paperless-env/`; its smoke test is `env_tests`.

pub(crate) mod client;
#[cfg(test)]
mod client_tests;
pub(crate) mod completion;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
pub(crate) mod fake_server;
pub mod form;
// the seam and the transfers have no caller before the completion, the download and the upload (#969, #970, #971): tests only
#[cfg(test)]
pub(crate) mod seam;
pub mod settings;
#[cfg(test)]
pub(crate) mod transfer;
#[cfg(test)]
mod transfer_tests;
