//! The contacts of the vault as the windows show them (ZAM-064, ZAM-066, #1017): what the other record of a contact says (`contact_view`,
//! "Also in Zammad", "Own contact"), the keys of the link between a contact of a source and the own address book and the person's
//! decision about it (`matching`). Host code, not part of the Zammad add-on: the windows (reading view, card, peek, `[[p` picker)
//! compute their views from the notes and know no source.
//!
//! The matching of the contacts of an add-on's address book with the own address books (`engine`, `service`, ZAM-063 to ZAM-065, EXT-115)
//! is the host's service: it runs after every run of the add-on and when an own note changes.

pub mod colour;
#[cfg(test)]
mod contact_ui_tests;
pub mod contact_view;
pub(crate) mod engine;
pub mod matching;
pub(crate) mod service;
