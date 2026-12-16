//! An account of an add-on as `config.toml` holds it (EXT-104): `[[addons.<id>.accounts]]`, with the fields the host owns
//! (`id`, `name`, `url`, `folder`, `sync_on_start`, `sync_hours`) and the fields of the manifest's `account_schema`
//! (text, number, checkbox, and lists of records). A `secret` field is never here: it is in the keyring (`credential.rs`).
//!
//! The accounts are read from and written into `Config::addons` (the table of the add-on, kept as it was read, EXT-048), so
//! the table of an add-on that is not installed, an entry this version cannot read and a field it does not know are written
//! back unchanged (EXT-050): [`write`] replaces the entries it could read and leaves the others where they were.

use serde_json::{json, Map, Value};
use shale_source_protocol::{AccountSchema, FieldKind, SchemaField};

/// The key of the list of accounts in the table `[addons.<id>]`.
pub const KEY: &str = "accounts";

/// The most hours between two runs a person may ask for (a year).
pub const MAX_SYNC_HOURS: u32 = 8760;

/// One account: the host's fields, and the values of the schema's fields (and of fields a newer version of the add-on wrote,
/// which are kept).
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    /// What names the account to the add-on and in the keyring (`shale-addon/<addon>/<id>/...`): made once, never changed.
    pub id: String,
    pub name: String,
    /// The address of the account's own server; the grant of the connection service is made from it (EXT-094).
    pub url: String,
    /// The folder of the add-on's notes below the addons folder (ADDON-006); empty: the add-on's own.
    pub folder: String,
    pub sync_on_start: bool,
    /// Hours between two runs; 0: no regular run (EXT-105).
    pub sync_hours: u32,
    pub values: Map<String, Value>,
}

impl Account {
    /// A new account with the defaults of `schema`: a run at the start and every hour.
    pub fn new(schema: &AccountSchema) -> Account {
        let values = schema.fields.iter().filter(|f| f.kind != FieldKind::Secret).map(|f| (f.id.clone(), default_of(f))).collect();
        Account { id: crate::random::random_hex(6), name: String::new(), url: String::new(), folder: String::new(), sync_on_start: true, sync_hours: 1, values }
    }

    /// The address without a trailing slash.
    pub fn base(&self) -> String {
        self.url.trim().trim_end_matches('/').to_string()
    }

    /// The account as the file holds it.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("name".into(), json!(self.name));
        m.insert("url".into(), json!(self.url));
        m.insert("folder".into(), json!(self.folder));
        m.insert("sync_on_start".into(), json!(self.sync_on_start));
        m.insert("sync_hours".into(), json!(self.sync_hours));
        for (k, v) in &self.values {
            m.entry(k.clone()).or_insert_with(|| v.clone());
        }
        Value::Object(m)
    }

    /// An entry of the file; none when it has no id (it is then kept as it is, not drawn).
    pub fn from_value(v: &Value) -> Option<Account> {
        let m = v.as_object()?;
        let id = m.get("id")?.as_str().filter(|i| !i.is_empty())?.to_string();
        let text = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let values = m.iter().filter(|(k, _)| !HOST_FIELDS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        Some(Account {
            id,
            name: text("name"),
            url: text("url"),
            folder: text("folder"),
            sync_on_start: m.get("sync_on_start").and_then(Value::as_bool).unwrap_or(true),
            sync_hours: m.get("sync_hours").and_then(Value::as_u64).map_or(1, |h| h.min(u64::from(MAX_SYNC_HOURS)) as u32),
            values,
        })
    }

    /// What is wrong with the account's address, in a sentence; none when it is fine: the part of [`Account::problem`] about `url`, which a call of the
    /// form checks too (EXT-390) without needing a name or a folder. `needs_url`: the add-on's credential goes to the account's own server (EXT-094).
    pub fn url_problem(&self, schema: &AccountSchema, needs_url: bool) -> Option<String> {
        // an account that names a login of the registry has the login's address (EXT-194), so it has none of its own to check
        let by_login = schema.fields.iter().any(|f| f.kind == FieldKind::Login);
        if !self.url.trim().is_empty() || (needs_url && !by_login) {
            if let Err(e) = crate::http_curl::check_url(self.base().as_str()) {
                return Some(format!("The address: {e}."));
            }
        }
        None
    }

    /// What is wrong with the account, in a sentence for the form; none when it can be saved. `needs_url`: the add-on's
    /// credential goes to the account's own server (EXT-094), so the address is required. `others` are the other accounts of
    /// the add-on (a name is used once).
    pub fn problem(&self, schema: &AccountSchema, needs_url: bool, others: &[&Account]) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("The account needs a name.".into());
        }
        if others.iter().any(|o| o.name.trim().eq_ignore_ascii_case(self.name.trim())) {
            return Some("Another account has this name.".into());
        }
        if let Some(p) = self.url_problem(schema, needs_url) {
            return Some(p);
        }
        // the folder is a name below the addons folder (ADDON-002, ADDON-003); an empty one is the add-on's own
        if !self.folder.trim().is_empty() {
            if let Err(e) = crate::addons::path::check_relative(&self.folder) {
                return Some(format!("The folder: {e}"));
            }
        }
        if self.sync_hours > MAX_SYNC_HOURS {
            return Some(format!("The hours between two runs are at most {MAX_SYNC_HOURS}."));
        }
        schema.fields.iter().filter(|f| f.kind != FieldKind::Secret).find_map(|f| field_problem(f, self.values.get(&f.id)))
    }
}

/// The fields the host owns in an account.
const HOST_FIELDS: [&str; 6] = ["id", "name", "url", "folder", "sync_on_start", "sync_hours"];

/// The value of a new field: the schema's default, else the empty one of its kind.
pub fn default_of(f: &SchemaField) -> Value {
    if let Some(d) = &f.default {
        return d.clone();
    }
    match f.kind {
        FieldKind::Number => json!(0),
        FieldKind::Checkbox => json!(false),
        FieldKind::List => json!([]),
        _ => json!(""),
    }
}

fn is_blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        _ => false,
    }
}

/// What is wrong with the value of one field (a required text is there, a number is a number, a list holds only records
/// of its columns and not more than `max_records`).
fn field_problem(f: &SchemaField, v: Option<&Value>) -> Option<String> {
    let label = &f.label;
    match &f.kind {
        FieldKind::Text | FieldKind::Login if f.required && is_blank(v) => Some(format!("{label} is required.")),
        FieldKind::Login if v.is_some_and(|v| !v.is_string()) => Some(format!("{label} must be a login of the list.")),
        FieldKind::Text if v.is_some_and(|v| !v.is_string()) => Some(format!("{label} must be text.")),
        FieldKind::Number => match v {
            Some(n) if n.as_f64().is_some_and(f64::is_finite) => None,
            None | Some(Value::Null) if !f.required => None,
            _ => Some(format!("{label} must be a number.")),
        },
        FieldKind::Checkbox if v.is_some_and(|v| !v.is_boolean()) => Some(format!("{label} must be ticked or not.")),
        FieldKind::List => {
            let rows = match v {
                None | Some(Value::Null) => &[][..],
                Some(Value::Array(a)) => a.as_slice(),
                _ => return Some(format!("{label} must be a list.")),
            };
            if f.required && rows.is_empty() {
                return Some(format!("{label} needs at least one entry."));
            }
            if f.max_records.is_some_and(|m| rows.len() as u64 > u64::from(m)) {
                return Some(format!("{label} holds at most {} entries.", f.max_records.unwrap_or_default()));
            }
            rows.iter().enumerate().find_map(|(i, r)| match r {
                Value::Object(m) => f.fields.iter().find_map(|c| field_problem(c, m.get(&c.id)).map(|p| format!("{label}, entry {}: {p}", i + 1))),
                _ => Some(format!("{label}, entry {}: is not a record.", i + 1)),
            })
        }
        _ => None,
    }
}

/// The accounts of add-on `addon` in the table of add-ons, in the order of the file.
pub fn read(addons: &Map<String, Value>, addon: &str) -> Vec<Account> {
    addons.get(addon).and_then(|t| t.get(KEY)).and_then(Value::as_array).map(|a| a.iter().filter_map(Account::from_value).collect()).unwrap_or_default()
}

/// Puts `accounts` into the table of add-on `addon`: the entries that could be read are replaced (in order) and the entries
/// that could not stay as they were, after them (EXT-050). No account: the list is left out of the file.
pub fn write(addons: &mut Map<String, Value>, addon: &str, accounts: &[Account]) {
    let kept: Vec<Value> = addons.get(addon).and_then(|t| t.get(KEY)).and_then(Value::as_array).map(|a| a.iter().filter(|v| Account::from_value(v).is_none()).cloned().collect()).unwrap_or_default();
    let list: Vec<Value> = accounts.iter().map(Account::to_value).chain(kept).collect();
    if list.is_empty() && !addons.contains_key(addon) {
        return;
    }
    let table = addons.entry(addon.to_string()).or_insert_with(|| Value::Object(Map::new()));
    if !table.is_object() {
        *table = Value::Object(Map::new());
    }
    if let Value::Object(t) = table {
        if list.is_empty() {
            t.remove(KEY);
        } else {
            t.insert(KEY.into(), Value::Array(list));
        }
    }
}

/// Adds `account`, or replaces the account with its id.
pub fn upsert(addons: &mut Map<String, Value>, addon: &str, account: Account) {
    let mut all = read(addons, addon);
    match all.iter_mut().find(|a| a.id == account.id) {
        Some(old) => *old = account,
        None => all.push(account),
    }
    write(addons, addon, &all);
}

/// Removes the account with `id`; whether there was one.
pub fn remove(addons: &mut Map<String, Value>, addon: &str, id: &str) -> bool {
    let mut all = read(addons, addon);
    let before = all.len();
    all.retain(|a| a.id != id);
    if all.len() == before {
        return false;
    }
    write(addons, addon, &all);
    true
}
