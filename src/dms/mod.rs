//! Paperless-ngx documents (ADR-0061, spec `docs/spec/dms.md`): the client core of phase 2 (#967): the
//! seam shaped like the Shale Source Protocol, the `curl` client with its version check, title search,
//! download of the archived PDF/A and upload with a duplicate check and task polling. The settings of phase 3 (#968) (`settings`, `form`)
//! were the first caller; the download is `fetch` and `pick` (#970), the upload `upload` and `upload_ui` (#971).
//! The `[[d ` completion of phase 4 (#969) is `completion`, drawn by `link_assist`.
//! The recognition of Paperless links of phase 7 (#972) is `links` (open, menu, preview) and `rewrite` (a server move).
//! The test stack of phase 1 (#966) is `tests/paperless-env/`; its smoke test is `env_tests`.

pub(crate) mod client;
#[cfg(all(test, unix))]
mod client_tests;
pub(crate) mod completion;
pub(crate) mod consent;
#[cfg(test)]
mod env_tests;
#[cfg(all(test, unix))]
pub(crate) mod fake_server;
pub(crate) mod fetch;
pub mod form;
pub(crate) mod links;
pub(crate) mod origin;
pub(crate) mod pick;
pub(crate) mod rewrite;
pub(crate) mod seam;
pub(crate) mod search;
pub mod settings;
pub(crate) mod transfer;
#[cfg(all(test, unix))]
mod transfer_tests;
pub(crate) mod upload;
pub(crate) mod upload_ui;
