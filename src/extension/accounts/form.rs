//! The form of one account on Settings → Add-ons (EXT-104): what the person typed, checked before it is saved, and the
//! secrets on their way into the keyring. The window draws it (`settings/addon_accounts.rs`) and puts the saved account into
//! `Config::addons`; nothing here draws.
//!
//! A secret (the manifest's `credential` field and the `secret` fields of its schema) is typed into the form and goes to the
//! keyring on a thread of its own (a keyring may ask for a password); the account reaches the settings file only after that
//! worked, and never holds the secret (EXT-094, EXT-104). A blank secret of an account that is edited keeps the stored one,
//! except when the address changed: a credential is for one server (EXT-042), so it is typed again.

use super::credential;
use super::model::Account;
use crate::secret::Secret;
use shale_source_protocol::{AccountSchema, FieldKind, Manifest};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

/// A secret field of the form: its id, what the person calls it and whether an account needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretField {
    pub id: String,
    pub label: String,
    pub required: bool,
}

/// The secret fields of a manifest's accounts: the credential first, then the `secret` fields of the schema.
pub fn secret_fields(manifest: &Manifest) -> Vec<SecretField> {
    let mut out: Vec<SecretField> = manifest.credential.iter().map(|c| SecretField { id: c.field.clone(), label: "Token or password".to_string(), required: true }).collect();
    for f in manifest.account_schema.iter().flat_map(|s| &s.fields).filter(|f| f.kind == FieldKind::Secret) {
        match out.iter_mut().find(|o| o.id == f.id) {
            Some(o) => o.label.clone_from(&f.label),
            None => out.push(SecretField { id: f.id.clone(), label: f.label.clone(), required: f.required }),
        }
    }
    out
}

struct Saving {
    rx: Receiver<Result<Result<(), String>, String>>,
    account: Account,
}

/// The account being added or edited.
pub struct Form {
    pub addon: String,
    /// The account is one that is in the settings already (an edit); false: a new account.
    pub editing: bool,
    pub account: Account,
    /// The secrets as typed, by field id; blank: not typed.
    pub secrets: BTreeMap<String, Secret>,
    pub problem: Option<String>,
    original_url: String,
    saving: Option<Saving>,
}

impl Form {
    pub fn new_account(addon: &str, schema: &AccountSchema) -> Form {
        Form { addon: addon.to_string(), editing: false, account: Account::new(schema), secrets: BTreeMap::new(), problem: None, original_url: String::new(), saving: None }
    }

    pub fn edit(addon: &str, account: &Account) -> Form {
        Form { addon: addon.to_string(), editing: true, original_url: account.base(), account: account.clone(), secrets: BTreeMap::new(), problem: None, saving: None }
    }

    /// A save is on its way into the keyring.
    pub fn busy(&self) -> bool {
        self.saving.is_some()
    }

    /// What is wrong with the form, in a sentence; none when it can be saved. `others` are the other accounts of the add-on.
    pub fn check(&self, manifest: &Manifest, others: &[Account]) -> Option<String> {
        let schema = manifest.account_schema.clone().unwrap_or_default();
        let others: Vec<&Account> = others.iter().filter(|a| a.id != self.account.id).collect();
        if let Some(p) = self.account.problem(&schema, manifest.credential.is_some(), &others) {
            return Some(p);
        }
        let address_changed = self.editing && self.account.base() != self.original_url;
        for f in secret_fields(manifest) {
            let typed = self.secrets.get(&f.id).is_some_and(|t| !t.is_empty());
            let kept = self.editing && !address_changed;
            if f.required && !typed && !kept {
                return Some(if address_changed && f.id == manifest.credential.as_ref().map_or("", |c| c.field.as_str()) { "The address changed: type the token or password again.".to_string() } else { format!("{} is required.", f.label) });
            }
        }
        None
    }

    /// Checks the form and starts keeping the typed secrets in the keyring; `notify` is called when that has ended (to repaint).
    /// A problem is put in [`Form::problem`] and nothing starts.
    pub fn save(&mut self, manifest: &Manifest, others: &[Account], notify: impl FnOnce() + Send + 'static) {
        if self.saving.is_some() {
            return;
        }
        if let Some(p) = self.check(manifest, others) {
            self.problem = Some(p);
            return;
        }
        self.problem = None;
        let wanted: Vec<String> = secret_fields(manifest).into_iter().map(|f| f.id).collect();
        let typed: Vec<(String, Secret)> = self.secrets.iter().filter(|(k, v)| !v.is_empty() && wanted.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        let (addon, id) = (self.addon.clone(), self.account.id.clone());
        let rx = crate::jobs::spawn(move || typed.iter().try_for_each(|(field, value)| credential::store(&addon, &id, field, value.expose())), notify);
        self.saving = Some(Saving { rx, account: self.account.clone() });
    }

    /// Takes in the end of the keyring step: the account that is saved, or the reason it was not (in [`Form::problem`]).
    pub fn poll(&mut self) -> Option<Account> {
        let saving = self.saving.take()?;
        match saving.rx.try_recv() {
            Err(TryRecvError::Empty) => {
                self.saving = Some(saving);
                None
            }
            Ok(Ok(Ok(()))) => {
                self.secrets.clear();
                Some(saving.account)
            }
            Ok(Ok(Err(why))) | Ok(Err(why)) => {
                self.problem = Some(why);
                None
            }
            Err(TryRecvError::Disconnected) => {
                self.problem = Some("The account could not be saved.".to_string());
                None
            }
        }
    }
}
