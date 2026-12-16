//! The diagrams of an add-on's file format in embeds and exports (EXT-362, EXT-388, #1439, ADR-0083): `![[x.drawio]]` shows the first page of the file, `![[x.drawio#Page name]]` the first page
//! of that name, in the editor, the reading view and every export that shows a drawing. **View only: nothing here writes, moves or removes a file of the vault.** No add-on is named in this
//! module; it is a shared module, so it cannot use the extension host (a feature): the shell gives it a [`PageSource`] and the host's sessions are behind it.
//!
//! * `source`: [`PageSource`], [`Claim`], [`PageSel`]. * `embedded`: one page with its checked pictures ([`Embedded`]). * `cache`: the cache by digest and version. * `service`: [`Service`], the
//!   non-blocking look for a frame ([`Service::look`]), the blocking page for an export ([`Service::get_blocking`]), the bounds of the jobs. * `embed`: the size and the painting of an embed.
//!   * `export`: a page as an SVG picture for an export.

mod cache;
mod embed;
mod embedded;
mod export;
mod service;
mod source;

#[cfg(test)]
mod service_tests;
#[cfg(test)]
pub(crate) mod test_source;

pub use embed::{face, fitted, paint, Face, Place};
pub use embedded::Embedded;
pub use export::{for_export, Exported, Form, Picture};
pub use service::service;
#[cfg(test)]
pub use service::{use_service, Service};
pub use source::{Ask, Claim, Fetched, PageSel, PageSource, Usable};
