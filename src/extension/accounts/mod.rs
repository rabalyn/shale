//! The accounts of an add-on (EXT-104, EXT-094, #1020): the host owns them, so every add-on has the same form, the same
//! file and the same keyring entries, and no add-on ever holds a credential.
//!
//! * [`model`]: an [`Account`] as `[[addons.<id>.accounts]]` of `config.toml` holds it, read from and written into
//!   `Config::addons` with what cannot be read kept as it was (EXT-050), and its checks.
//! * [`credential`]: the keyring entries `shale-addon/<id>/<account>/<field>` and the [`Grant`](crate::connect::Grant) and
//!   [`Credentials`](crate::connect::Credentials) the host makes from the manifest's `credential`.
//! * [`logins`]: the accounts' side of the logins registry (EXT-194): the login an account names, the account as the add-on is told of it, and who uses a login.
//! * [`form`]: the form of one account, checked before it is saved, with its secrets going to the keyring.
//!
//! [`registration`] says what the host tells a started add-on about the accounts it has: which names the add-on may use
//! (EXT-005) and how a request for each is answered (EXT-062).

pub mod credential;
pub mod form;
pub mod login_form;
pub mod logins;
pub mod model;

#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;

pub use model::Account;

use super::net::Builder;
use serde_json::{Map, Value};
use shale_source_protocol::{feature, Family, Manifest};
use std::collections::{HashMap, HashSet};

/// The features of protocol 1.1 the host serves with the accounts (EXT-094, EXT-104, EXT-105, EXT-289): the host announces them in its
/// `hello`, and an add-on that lists them too uses them. The other features of 1.1 are announced by the steps that build them.
/// `sync-pending` names, in the params of `sync`, the proposals the host accepted and has not written yet.
pub const FEATURES: [&str; 4] = [feature::CREDENTIAL_STORED, feature::ACCOUNT_SCHEMA, feature::SYNC_CONFIRM, feature::SYNC_PENDING];

/// What the calendars of an add-on need both sides to speak (EXT-192): the versions of items, the writes, the discovery of collections. The one list of it
/// (#1454): every host that talks to a calendar add-on announces all of them, or the add-on refuses each `sync` and `invoke`.
pub const CALENDAR_NEEDS: [&str; 3] = [feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY];

/// The features the host announces to an add-on for the families of items its manifest offers, beside [`FEATURES`].
pub fn family_features(manifest: Option<&Manifest>) -> &'static [&'static str] {
    if manifest.is_some_and(|m| m.families.contains(&Family::Icalendar)) {
        &CALENDAR_NEEDS
    } else {
        &[]
    }
}

/// What the host tells a started add-on about its accounts.
#[derive(Default)]
pub struct Registration {
    /// The ids of the accounts the add-on has; a message that names another is dropped (EXT-005).
    pub ids: HashSet<String>,
    /// How a request for an account's connection is answered: for the accounts of an add-on whose manifest declares a credential.
    pub built: HashMap<String, Builder>,
}

/// The accounts of `addon` in `addons` (the settings file's table) and how their connections are made from its `manifest`
/// (none known: the accounts are listed and have no connection). `registry` is the logins registry (EXT-194): an account that names a login has the
/// login's address and credentials, and the add-on is told the login's id and name and never the password.
pub fn registration(addons: &Map<String, Value>, registry: &[crate::logins::Login], addon: &str, manifest: Option<&Manifest>) -> Registration {
    let accounts = model::read(addons, addon);
    let decl = manifest.and_then(|m| m.credential.as_ref());
    let built = decl
        .map(|d| {
            accounts
                .iter()
                .map(|a| {
                    let login = logins::login_of(a, registry).cloned();
                    (a.id.clone(), credential::builder(addon, d, &logins::resolve(a, registry), login))
                })
                .collect()
        })
        .unwrap_or_default();
    Registration { ids: accounts.into_iter().map(|a| a.id).collect(), built }
}
