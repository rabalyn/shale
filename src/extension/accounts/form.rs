//! The form of one account on Settings → Add-ons (EXT-104): what the person typed, checked before it is saved, and the
//! secrets on their way into the keyring. The window draws it (`settings/addon_accounts.rs`) and puts the saved account into
//! `Config::addons`; nothing here draws.
//!
//! A secret (the manifest's `credential` field and the `secret` fields of its schema) is typed into the form and goes to the
//! keyring on a thread of its own (a keyring may ask for a password); the account reaches the settings file only after that
//! worked, and never holds the secret (EXT-094, EXT-104). A blank secret of an account that is edited keeps the stored one,
//! except when the address changed: a credential is for one server (EXT-042), so it is typed again.
//!
//! The buttons of the form (a manifest's account actions and its row actions) make calls of their own (EXT-390): each runs in a helper that is started for
//! it, from the account as the form holds it now, on a job; [`Form::call_secret`] says which secret that helper uses.

use super::credential;
use super::logins;
use super::model::Account;
use crate::logins::Login;
use crate::secret::Secret;
use serde_json::{json, Map, Value};
use shale_source_protocol::{AccountSchema, FieldKind, Manifest, RowAction};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

/// What a person is told when the address of an account that is edited changed and no secret was typed (EXT-042, EXT-390): a stored secret is for the server it
/// was stored for.
const ADDRESS_CHANGED: &str = "The address changed: type the token or password again.";

/// The parameters of a row action for one record (EXT-104): each parameter the declaration names, with the value of the column it names.
pub fn row_params(action: &RowAction, record: &Value) -> Value {
    Value::Object(action.params.iter().map(|(param, column)| (param.clone(), record.get(column).cloned().unwrap_or(Value::Null))).collect())
}

/// The answer of a call of the form on its way (EXT-390): what its job brings, the add-on's answer or the reason there is none, or the reason the job ended
/// without one.
pub type Answer = Receiver<Result<Result<Value, String>, String>>;

/// What a pressed row action is doing or said (EXT-104).
enum Call {
    Running(Answer),
    /// The answer's `summary` text, or the error in the add-on's words.
    Said(Result<String, String>),
}

/// The answer, when it has come (without waiting); a job that ended without one is an answer in words.
fn arrived(answer: &Answer) -> Option<Result<Value, String>> {
    match answer.try_recv() {
        Err(TryRecvError::Empty) => None,
        Ok(Ok(result)) => Some(result),
        Ok(Err(why)) => Some(Err(why)),
        Err(TryRecvError::Disconnected) => Some(Err("The call ended without an answer.".to_string())),
    }
}

/// Which secret a call of the form is made with (EXT-390, EXT-042).
#[derive(Debug, PartialEq, Eq)]
pub enum CallSecret {
    /// The secret typed in the form, for the address typed: held in memory only.
    Typed(Secret),
    /// The stored secret of the keyring: the account is saved and its address is the one the secret was stored for.
    Stored,
    /// The credential is a login of the registry (EXT-194): the call is made from the login the form names.
    Login,
}

/// A row action that was pressed: what it was asked, so that an answer is only shown for the row as it was asked about, and the state.
struct RowCall {
    asked: Value,
    call: Call,
}

/// What the form shows beside a row of a list with a row action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState {
    Idle,
    Running,
    Said(Result<String, String>),
}

/// The text of an answer of an action of the form: its `summary`, else its `lines` one under the other, or the answer as it is.
fn said(addon: &str, answer: &Value) -> String {
    if let Some(summary) = answer.get("summary").and_then(Value::as_str) {
        return summary.to_string();
    }
    match answer.get("lines").and_then(Value::as_array) {
        Some(lines) if !lines.is_empty() => lines.iter().filter_map(|line| said_line(addon, line)).collect::<Vec<_>>().join("\n"),
        _ => answer.to_string(),
    }
}

/// One line of an answer: a plain string as it is, or a text of the protocol (EXT-577) resolved in the add-on's language files.
fn said_line(addon: &str, line: &Value) -> Option<String> {
    if let Some(plain) = line.as_str() {
        return Some(plain.to_string());
    }
    let text = serde_json::from_value::<shale_source_protocol::Text>(line.clone()).ok()?;
    Some(crate::extension::texts::text(addon, &text))
}

/// What the answer of an account action puts into a list of the account (EXT-104, #1101): `records` is `{"list": id, "items": [record]}`
/// and the first item that no row of the list holds yet is added, for the person to edit (the columns it leaves out get their defaults when
/// the list is drawn). The sentence to show when the answer had `records`; none: the answer is only text.
fn add_example(values: &mut Map<String, Value>, answer: &Value) -> Option<String> {
    let records = answer.get("records")?;
    let list = records.get("list")?.as_str()?;
    let items = records.get("items")?.as_array()?;
    let rows = values.entry(list.to_string()).or_insert_with(|| json!([]));
    let rows = rows.as_array_mut()?;
    let held = |item: &Value, row: &Value| item.as_object().is_some_and(|o| o.iter().all(|(k, v)| row.get(k) == Some(v)));
    let Some(item) = items.iter().find(|item| !rows.iter().any(|row| held(item, row))) else {
        return Some("All the examples are in the list already.".to_string());
    };
    let said = item.get("name").and_then(Value::as_str).map_or_else(|| "Added an example to the list.".to_string(), |n| format!("Added the example “{n}” to the list."));
    rows.push(item.clone());
    Some(said)
}

/// A secret field of the form: its id, what the person calls it and whether an account needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretField {
    pub id: String,
    pub label: String,
    pub required: bool,
}

/// The secret fields of a manifest's accounts: the credential first, then the `secret` fields of the schema.
pub fn secret_fields(manifest: &Manifest) -> Vec<SecretField> {
    // an account that names a login of the registry has its credential from it (EXT-194): there is nothing to type for the manifest's own
    let by_login = manifest.account_schema.iter().flat_map(|s| &s.fields).any(|f| f.kind == FieldKind::Login);
    let mut out: Vec<SecretField> = manifest.credential.iter().filter(|_| !by_login).map(|c| SecretField { id: c.field.clone(), label: "Token or password".to_string(), required: true }).collect();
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
    /// The row actions that were pressed, by the id of the list and the row (EXT-104).
    calls: BTreeMap<(String, usize), RowCall>,
    /// The account actions that were pressed (the buttons of the form), by the id of the manifest action (EXT-104, #1101).
    account_calls: BTreeMap<String, Call>,
}

impl Form {
    pub fn new_account(addon: &str, schema: &AccountSchema) -> Form {
        Form { addon: addon.to_string(), editing: false, account: Account::new(schema), secrets: BTreeMap::new(), problem: None, original_url: String::new(), saving: None, calls: BTreeMap::new(), account_calls: BTreeMap::new() }
    }

    pub fn edit(addon: &str, account: &Account) -> Form {
        Form { addon: addon.to_string(), editing: true, original_url: account.base(), account: account.clone(), secrets: BTreeMap::new(), problem: None, saving: None, calls: BTreeMap::new(), account_calls: BTreeMap::new() }
    }

    /// What a row action of `list` asks for row `row` with the form as it is now: the parameters and everything else in the account's values,
    /// so an answer is shown only while neither changed (the preview of a query depends on the account's limit too).
    pub fn asked(&self, action: &RowAction, list: &str, row: usize) -> Option<Value> {
        let record = self.account.values.get(list)?.as_array()?.get(row)?;
        Some(json!({"params": row_params(action, record), "values": self.account.values}))
    }

    /// A row action was sent: its answer comes to [`Form::poll_calls`].
    pub fn start_call(&mut self, list: &str, row: usize, asked: Value, answer: Answer) {
        self.calls.insert((list.to_string(), row), RowCall { asked, call: Call::Running(answer) });
    }

    /// Whether the row action of row `row` of `list` is being answered (a press then starts nothing, EXT-390).
    pub fn row_running(&self, list: &str, row: usize) -> bool {
        matches!(self.calls.get(&(list.to_string(), row)), Some(RowCall { call: Call::Running(_), .. }))
    }

    /// A row action that could not be sent.
    pub fn fail_call(&mut self, list: &str, row: usize, asked: Value, why: String) {
        self.calls.insert((list.to_string(), row), RowCall { asked, call: Call::Said(Err(why)) });
    }

    /// An account action was sent: its answer comes to [`Form::poll_calls`].
    pub fn start_action(&mut self, action: &str, answer: Answer) {
        self.account_calls.insert(action.to_string(), Call::Running(answer));
    }

    /// An account action that could not be sent.
    pub fn fail_action(&mut self, action: &str, why: String) {
        self.account_calls.insert(action.to_string(), Call::Said(Err(why)));
    }

    /// What the button of account action `action` shows: nothing, a spinner, or the answer.
    pub fn action_state(&self, action: &str) -> RowState {
        match self.account_calls.get(action) {
            Some(Call::Running(_)) => RowState::Running,
            Some(Call::Said(r)) => RowState::Said(r.clone()),
            None => RowState::Idle,
        }
    }

    /// What row `row` of `list` shows: nothing, a spinner, or the answer, when it was asked about the row as it is (`asked`, from [`Form::asked`]).
    pub fn row_state(&self, list: &str, row: usize, asked: Option<&Value>) -> RowState {
        match self.calls.get(&(list.to_string(), row)) {
            Some(RowCall { call: Call::Running(_), .. }) => RowState::Running,
            Some(RowCall { asked: was, call: Call::Said(r) }) if Some(was) == asked => RowState::Said(r.clone()),
            _ => RowState::Idle,
        }
    }

    /// Takes in the answers that have come, without waiting; whether a request is still on its way.
    pub fn poll_calls(&mut self) -> bool {
        let mut waiting = false;
        let addon = self.addon.clone();
        for c in self.calls.values_mut() {
            if let Call::Running(rx) = &c.call {
                match arrived(rx) {
                    None => waiting = true,
                    Some(answer) => c.call = Call::Said(answer.map(|v| said(&addon, &v))),
                }
            }
        }
        for c in self.account_calls.values_mut() {
            if let Call::Running(rx) = &*c {
                match arrived(rx) {
                    None => waiting = true,
                    Some(answer) => *c = Call::Said(answer.map(|v| add_example(&mut self.account.values, &v).unwrap_or_else(|| said(&addon, &v)))),
                }
            }
        }
        waiting
    }

    /// The account is one that is edited and its address is not the one it was saved with: a secret stored for it is for another server (EXT-042).
    fn address_changed(&self) -> bool {
        self.editing && self.account.base() != self.original_url
    }

    /// What is wrong with the account's address, which a call of the form is not made with (EXT-390): the part of the check of saving that is about `url`, not
    /// the name and the folder, which a call does not need.
    pub fn call_problem(&self, manifest: &Manifest) -> Option<String> {
        self.account.url_problem(&manifest.account_schema.clone().unwrap_or_default(), manifest.credential.is_some())
    }

    /// Which secret a call of the form is made with, or why there is none (EXT-390, EXT-042; nothing is started then):
    /// * the secret typed in the form, for the address typed (it is held in memory only: never in the keyring, the settings, a log or the add-on);
    /// * not typed, a saved account whose address is unchanged: the stored one;
    /// * not typed, a saved account whose address changed: none, a stored secret is never sent to another server than the one it was stored for;
    /// * not typed, a new account: none, the missing field is named;
    /// * a credential that is a login of the registry (EXT-194): the login the form has chosen, none chosen is said.
    pub fn call_secret(&self, manifest: &Manifest, registry: &[Login]) -> Result<CallSecret, String> {
        let name = crate::extension::app::page::name_of(&self.addon);
        let decl = manifest.credential.as_ref().ok_or_else(|| format!("{name} has no credential to connect with"))?;
        if let Some(by_login) = manifest.account_schema.iter().flat_map(|s| &s.fields).find(|f| f.kind == FieldKind::Login) {
            return logins::login_of(&self.account, registry).map(|_| CallSecret::Login).ok_or_else(|| format!("{} is required.", by_login.label));
        }
        if let Some(typed) = self.secrets.get(&decl.field).filter(|t| !t.is_empty()) {
            return Ok(CallSecret::Typed(typed.clone()));
        }
        match (self.editing, self.address_changed()) {
            (true, false) => Ok(CallSecret::Stored),
            (true, true) => Err(ADDRESS_CHANGED.to_string()),
            (false, _) => {
                let label = secret_fields(manifest).into_iter().find(|f| f.id == decl.field).map_or_else(|| "Token or password".to_string(), |f| f.label);
                Err(format!("{label} is required."))
            }
        }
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
        let address_changed = self.address_changed();
        for f in secret_fields(manifest) {
            let typed = self.secrets.get(&f.id).is_some_and(|t| !t.is_empty());
            let kept = self.editing && !address_changed;
            if f.required && !typed && !kept {
                return Some(if address_changed && f.id == manifest.credential.as_ref().map_or("", |c| c.field.as_str()) { ADDRESS_CHANGED.to_string() } else { format!("{} is required.", f.label) });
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
