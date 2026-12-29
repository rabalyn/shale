//! A vault as a Hugo site (SITE, #630): the notes the publishing rules choose are written as a
//! complete Hugo tree (content, data files, config and the Shale theme) that `hugo` and `pagefind`
//! build into a wiki. Nothing of a note that is not chosen is ever written (SITE-010).
//!
//! The folder has one small module per concern: `rules` (which notes), `slug` (their URLs), `svg` (a drawing as a picture),
//! `anchor` (Hugo's heading ids), `front` (front matter), `html_form` and `html_addr` (the raw HTML of a note, SITE-103…SITE-107; the reading of tags, attributes and addresses is `markdown::html_raw`, `html_attrs` and `html_url`), `body` (a note's text: links, embeds,
//! math), `plan` (everything that is written), `write` (the atomic write and the manifest), `theme`
//! (the vendored Hugo theme), `publish` (the push to the publish remote, SITE-062…SITE-076) and `cli`
//! (`shale export-site`).

pub(crate) mod address;
pub(crate) mod anchor;
pub(crate) mod boards;
pub(crate) mod body;
pub(crate) mod callout;
pub(crate) mod cli;
pub(crate) mod drawings;
pub(crate) mod footnote_notes;
pub(crate) mod front;
pub(crate) mod html_addr;
pub(crate) mod html_form;
pub(crate) mod job;
pub(crate) mod personal;
pub(crate) mod personal_ui;
pub(crate) mod plan;
pub(crate) mod publish;
pub(crate) mod scope;
pub(crate) mod slug;
pub(crate) mod svg;
pub(crate) mod theme;
pub(crate) mod thesis;
pub(crate) mod write;

#[cfg(test)]
mod boards_tests;
#[cfg(test)]
mod cli_tests;
#[cfg(test)]
mod diagram_embed_tests;
#[cfg(test)]
mod diagram_tests;
#[cfg(test)]
mod drawing_privacy_tests;
#[cfg(test)]
mod drawing_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod footnote_notes_tests;
#[cfg(test)]
mod html_addr_export_tests;
#[cfg(test)]
mod html_addr_tests;
#[cfg(test)]
mod html_export_tests;
#[cfg(test)]
mod html_form_tests;
#[cfg(test)]
mod hugo_addr_tests;
#[cfg(test)]
mod hugo_html_tests;
#[cfg(test)]
mod hugo_phase2_tests;
#[cfg(test)]
mod hugo_sitemap_tests;
#[cfg(test)]
mod hugo_tests;
#[cfg(test)]
mod page_view_tests;
#[cfg(test)]
mod person_tests;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
mod svg_check_tests;
#[cfg(test)]
mod svg_tests;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod thesis_tests;
#[cfg(all(test, unix))]
mod ui_tests;
