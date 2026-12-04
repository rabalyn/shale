//! The contacts of the vault as the windows show them (ZAM-064, ZAM-066, #1017): what the other record of a contact says (`contact_view`,
//! "Also in Zammad", "Own contact"), the keys of the link between a contact of a source and the own address book and the person's
//! decision about it (`matching`). Host code, not part of the Zammad add-on: the windows (reading view, card, peek, `[[p` picker)
//! compute their views from the notes and know no source.
//!
//! The matching engine (`engine`, ZAM-063 to ZAM-065) is test only until the port of the contacts into the Zammad add-on wires it (#1017).

#[cfg(test)]
mod contact_ui_tests;
pub mod contact_view;
#[cfg(test)]
pub(crate) mod engine;
pub mod matching;
