//! The accounts of an add-on (EXT-104, EXT-094, #1020): the host owns them, so every add-on has the same form, the same
//! file and the same keyring entries, and no add-on ever holds a credential.
//!
//! * [`model`]: an [`Account`] as `[[addons.<id>.accounts]]` of `config.toml` holds it, read from and written into
//!   `Config::addons` with what cannot be read kept as it was (EXT-050), and its checks.
//! * [`credential`]: the keyring entries `shale-addon/<id>/<account>/<field>` and the [`Grant`](crate::connect::Grant) and
//!   [`Credentials`](crate::connect::Credentials) the host makes from the manifest's `credential`.
//! * [`form`]: the form of one account, checked before it is saved, with its secrets going to the keyring.
//!
//! [`registration`] says what the host tells a started add-on about the accounts it has: which names the add-on may use
//! (EXT-005) and how a request for each is answered (EXT-062).

pub mod credential;
pub mod form;
pub mod model;

#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;

pub use model::Account;

use super::net::Builder;
use serde_json::{Map, Value};
use shale_source_protocol::{feature, Manifest};
use std::collections::{HashMap, HashSet};

/// The features of protocol 1.1 the host serves with the accounts (EXT-094, EXT-104, EXT-105): the host announces them in its
/// `hello`, and an add-on that lists them too uses them. The other features of 1.1 are announced by the steps that build them.
pub const FEATURES: [&str; 3] = [feature::CREDENTIAL_STORED, feature::ACCOUNT_SCHEMA, feature::SYNC_CONFIRM];

/// What the host tells a started add-on about its accounts.
#[derive(Default)]
pub struct Registration {
    /// The ids of the accounts the add-on has; a message that names another is dropped (EXT-005).
    pub ids: HashSet<String>,
    /// How a request for an account's connection is answered: for the accounts of an add-on whose manifest declares a credential.
    pub built: HashMap<String, Builder>,
}

/// The accounts of `addon` in `addons` (the settings file's table) and how their connections are made from its `manifest`
/// (none known: the accounts are listed and have no connection).
pub fn registration(addons: &Map<String, Value>, addon: &str, manifest: Option<&Manifest>) -> Registration {
    let accounts = model::read(addons, addon);
    let decl = manifest.and_then(|m| m.credential.as_ref());
    let built = decl.map(|d| accounts.iter().map(|a| (a.id.clone(), credential::builder(addon, d, a))).collect()).unwrap_or_default();
    Registration { ids: accounts.into_iter().map(|a| a.id).collect(), built }
}
