//! What a manifest declares about accounts and credentials (#1020): the credential of the account (EXT-094, feature
//! `credential-stored`) and the schema of the account form (EXT-104, feature `account-schema`). Both are data the host
//! reads at install; the add-on never sees a secret.

use super::flow::FieldKind;
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_SMALL_LIST, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

open_enum! {
    /// How the host puts a stored credential on a request (EXT-094).
    CredentialScheme {
        /// `Authorization: Token token=<value>`.
        Token = "token",
        /// `Authorization: Bearer <value>`.
        Bearer = "bearer",
        /// `Authorization: Basic` with the account's user name and the value.
        Basic = "basic",
        /// `x-api-key: <value>` (EXT-443).
        ApiKey = "api-key",
        /// `Authorization: Token <value>`, or `Bearer <value>` when the value begins with `bearer_prefix` (EXT-443).
        AuthToken = "auth-token",
    }
}

/// The manifest's `credential` (EXT-094): which sign-in field holds the secret and how the host presents it. The
/// host builds the account's grant (its own server from the account's `url`, plus `hosts`) and its credentials from
/// the secret it stored, so the add-on needs no `capabilities.network` entry and never sees the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialDecl {
    /// The id of the password field (or the OAuth `code` step) whose value is the secret.
    pub field: String,
    pub scheme: CredentialScheme,
    /// For `basic`: the id of the account field that holds the user name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_field: Option<String>,
    /// Hosts besides the account's own server that the credential may be sent to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// The account's own server (the one that gets the credential) is another host than the one of its address: the host of the address to the
    /// host of the server (`github.com` to `api.github.com`, FRG-112). Both are plain host names; the server is reached at port 443 over https.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub own_hosts: std::collections::BTreeMap<String, String>,
    /// With `auth-token`: a value that begins with this is sent as `Bearer` instead of `Token`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bearer_prefix: Option<String>,
}

/// The fields the host owns in every account (EXT-104); a schema field of the same id is refused.
pub const HOST_ACCOUNT_FIELDS: [&str; 6] = ["id", "name", "url", "folder", "sync_on_start", "sync_hours"];

/// The most records a list field may be declared to hold.
pub const MAX_RECORDS: u32 = 10_000;
/// The longest `bearer_prefix` of a credential, in bytes.
pub const MAX_BEARER_PREFIX: usize = 32;

/// One field of the account form (EXT-104). A `list` field holds records, each a row of `fields` (of the other kinds,
/// except `secret`); a field of another kind has no `fields`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchemaField {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub required: bool,
    /// The value of a new account or record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// The columns of a record (a `list` field only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<SchemaField>,
    /// The most records of a `list` field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_records: Option<u32>,
    /// A button on each row of a `list` field that invokes an action of the manifest with the row's values (EXT-104, #1094).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_action: Option<RowAction>,
}

/// The button of a row (EXT-104): the host draws it with `label` on each record of the list, and a press sends `invoke` of the
/// manifest action `action`; its `params` are the row's columns named here: `{"text": "search"}` sends the parameter `text` with the
/// value of the column `search`. The host knows nothing of what the action does; the answer's `summary` text, or its error, is shown
/// under the row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowAction {
    /// The id of an action of the manifest.
    pub action: String,
    pub label: String,
    /// Parameter name to the id of a column of the record.
    #[serde(default)]
    pub params: std::collections::BTreeMap<String, String>,
}

/// The longest the values of an account record may be, as JSON text, in bytes.
pub const MAX_RECORD_VALUES: usize = 64 * 1024;

/// The account as the host sends it with a request that needs it (EXT-104, feature `account-schema`): the host's fields `name`, `url`
/// and `folder`, and the values of the manifest's `account_schema` fields by their ids (a list field is an array of records), flat in
/// the same object. **Never a secret**: a field of the kind `secret` is the host's, the add-on gets only its own credentials through
/// `http/request` (EXT-094).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountRecord {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub folder: String,
    #[serde(flatten)]
    pub values: Map<String, Value>,
}

impl Validate for AccountRecord {
    fn validate(&self) -> Result<(), ValidationError> {
        check_text("account.name", &self.name, MAX_TEXT)?;
        check_text("account.url", &self.url, MAX_TEXT)?;
        check_text("account.folder", &self.folder, MAX_TEXT)?;
        if self.url.chars().any(char::is_control) {
            return Err(fail("account.url", "has a control character"));
        }
        let size = serde_json::to_string(&self.values).map_or(usize::MAX, |s| s.len());
        if size > MAX_RECORD_VALUES {
            return Err(fail("account.values", format!("are more than {MAX_RECORD_VALUES} bytes")));
        }
        Ok(())
    }
}

/// The manifest's `account_schema` (EXT-104): the fields of an account besides the host's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountSchema {
    #[serde(default)]
    pub fields: Vec<SchemaField>,
    /// The accounts have something to sync; false: the add-on only answers (links, cards) and no sync is ever asked of it (EXT-456).
    #[serde(default = "syncs", skip_serializing_if = "is_true")]
    pub sync: bool,
}

impl Default for AccountSchema {
    fn default() -> Self {
        AccountSchema { fields: Vec::new(), sync: true }
    }
}

fn syncs() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

fn check_field(path: &str, f: &SchemaField, in_record: bool, seen: &mut Vec<String>) -> Result<(), ValidationError> {
    let at = format!("{path}.{}", f.id);
    check_id(&format!("{path}.id"), &f.id)?;
    if seen.contains(&f.id) {
        return Err(fail(&at, "is used twice"));
    }
    seen.push(f.id.clone());
    check_text(&format!("{at}.label"), &f.label, MAX_TEXT)?;
    if let Some(h) = &f.help {
        check_text(&format!("{at}.help"), h, MAX_TEXT)?;
    }
    if let Some(d) = &f.default {
        check_text(&format!("{at}.default"), &d.to_string(), MAX_TEXT)?;
    }
    match &f.kind {
        FieldKind::List => {
            if in_record {
                return Err(fail(&at, "a record cannot hold a list"));
            }
            if f.fields.is_empty() {
                return Err(fail(&at, "a list has no columns"));
            }
            check_len(&format!("{at}.fields"), f.fields.len(), MAX_SMALL_LIST)?;
            if f.max_records.is_some_and(|m| m == 0 || m > MAX_RECORDS) {
                return Err(fail(&format!("{at}.max_records"), format!("is not between 1 and {MAX_RECORDS}")));
            }
            let mut columns = Vec::new();
            f.fields.iter().try_for_each(|c| check_field(&at, c, true, &mut columns))?;
            if let Some(a) = &f.row_action {
                check_id(&format!("{at}.row_action.action"), &a.action)?;
                check_text(&format!("{at}.row_action.label"), &a.label, MAX_TEXT)?;
                check_len(&format!("{at}.row_action.params"), a.params.len(), MAX_SMALL_LIST)?;
                for (param, column) in &a.params {
                    check_id(&format!("{at}.row_action.params"), param)?;
                    if !columns.contains(column) {
                        return Err(fail(&format!("{at}.row_action.params.{param}"), format!("names the column {column:?}, which the list does not have")));
                    }
                }
            }
            Ok(())
        }
        FieldKind::Secret if in_record => Err(fail(&at, "a record cannot hold a secret")),
        FieldKind::Login if in_record => Err(fail(&at, "a record cannot hold a login")),
        FieldKind::Text | FieldKind::Number | FieldKind::Checkbox | FieldKind::Secret | FieldKind::Login => {
            if !f.fields.is_empty() || f.max_records.is_some() || f.row_action.is_some() {
                return Err(fail(&at, "only a list has columns, a size and a row action"));
            }
            Ok(())
        }
        FieldKind::Password => Err(fail(&at, "a password is a secret here")),
        FieldKind::Other(k) => Err(fail(&format!("{at}.kind"), format!("{k:?} is not a kind of this protocol version"))),
    }
}

impl Validate for AccountSchema {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("account_schema.fields", self.fields.len(), MAX_SMALL_LIST)?;
        let mut seen: Vec<String> = Vec::new();
        for f in &self.fields {
            if HOST_ACCOUNT_FIELDS.contains(&f.id.as_str()) {
                return Err(fail(&format!("account_schema.{}", f.id), "is a field the host owns"));
            }
            check_field("account_schema", f, false, &mut seen)?;
        }
        Ok(())
    }
}

impl Validate for CredentialDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("credential.field", &self.field)?;
        match (&self.scheme, &self.user_field) {
            (CredentialScheme::Other(s), _) => return Err(fail("credential.scheme", format!("{s:?} is not a scheme of this protocol version"))),
            (CredentialScheme::Basic, None) => return Err(fail("credential.user_field", "basic needs the field of the user name")),
            (CredentialScheme::Basic, Some(u)) => check_id("credential.user_field", u)?,
            (_, Some(_)) => return Err(fail("credential.user_field", "only basic has a user name")),
            (_, None) => {}
        }
        if let Some(p) = &self.bearer_prefix {
            if self.scheme != CredentialScheme::AuthToken {
                return Err(fail("credential.bearer_prefix", "goes only with auth-token"));
            }
            if p.is_empty() || p.len() > MAX_BEARER_PREFIX || !p.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(fail("credential.bearer_prefix", "is not a short word of visible ASCII characters"));
            }
        }
        check_len("credential.hosts", self.hosts.len(), MAX_SMALL_LIST)?;
        check_len("credential.own_hosts", self.own_hosts.len(), MAX_SMALL_LIST)?;
        for h in self.hosts.iter().chain(self.own_hosts.keys()).chain(self.own_hosts.values()) {
            check_id("credential.hosts", h)?;
            if h.contains('/') || h.chars().any(char::is_whitespace) {
                return Err(fail("credential.hosts", format!("{h:?} is not a plain host name")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field(id: &str, kind: FieldKind) -> SchemaField {
        SchemaField { id: id.into(), label: id.into(), kind, required: false, default: None, help: None, fields: vec![], max_records: None, row_action: None }
    }

    fn schema() -> AccountSchema {
        let queries = SchemaField { fields: vec![field("name", FieldKind::Text), field("search", FieldKind::Text), field("paused", FieldKind::Checkbox)], max_records: Some(50), ..field("queries", FieldKind::List) };
        AccountSchema { sync: true, fields: vec![field("token", FieldKind::Secret), field("max_file_mb", FieldKind::Number), queries] }
    }

    // spec: EXT-104
    #[test]
    fn ext_104_an_account_schema_with_a_list_and_a_secret_round_trips_and_validates() {
        let s = schema();
        s.validate().unwrap();
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["fields"][2]["kind"], json!("list"));
        assert_eq!(v["fields"][0]["kind"], json!("secret"));
        assert_eq!(serde_json::from_value::<AccountSchema>(v).unwrap(), s);
        let bare: SchemaField = serde_json::from_value(json!({"id": "a", "label": "A", "kind": "text", "future": 1})).unwrap();
        assert!(!bare.required && bare.fields.is_empty() && bare.max_records.is_none());
        assert_eq!(serde_json::from_value::<AccountSchema>(json!({})).unwrap(), AccountSchema::default());
    }

    // spec: EXT-456
    #[test]
    fn ext_456_accounts_sync_unless_the_manifest_says_they_do_not() {
        let old: AccountSchema = serde_json::from_value(json!({"fields": []})).unwrap();
        assert!(old.sync, "a manifest without the word syncs as before");
        assert!(serde_json::to_value(&old).unwrap().get("sync").is_none(), "the default is not written");
        let never: AccountSchema = serde_json::from_value(json!({"sync": false})).unwrap();
        assert!(!never.sync);
        assert_eq!(serde_json::to_value(&never).unwrap()["sync"], json!(false));
        never.validate().unwrap();
    }

    // spec: EXT-194
    #[test]
    fn ext_194_the_login_field_kind_is_valid_in_an_account_schema_but_not_in_a_record_and_an_unknown_kind_is_still_refused() {
        let with = |f: SchemaField| AccountSchema { sync: true, fields: vec![f] };
        let login = field("server", FieldKind::Login);
        with(login.clone()).validate().unwrap();
        assert_eq!(serde_json::to_value(&login).unwrap()["kind"], json!("login"));
        assert_eq!(serde_json::from_value::<SchemaField>(json!({"id": "s", "label": "S", "kind": "login"})).unwrap().kind, FieldKind::Login);
        let rows = SchemaField { fields: vec![login], ..field("rows", FieldKind::List) };
        assert!(with(rows).validate().is_err(), "a row of a list is no account: no login in it");
        assert!(with(SchemaField { fields: vec![field("x", FieldKind::Text)], ..field("s", FieldKind::Login) }).validate().is_err(), "columns on a login");
        assert!(with(field("s", FieldKind::Other("server".into()))).validate().is_err());
    }

    // spec: EXT-104
    #[test]
    fn ext_104_a_schema_that_breaks_the_rules_is_refused() {
        let with = |f: SchemaField| AccountSchema { sync: true, fields: vec![f] };
        let list = |cols: Vec<SchemaField>| SchemaField { fields: cols, ..field("rows", FieldKind::List) };
        for host in HOST_ACCOUNT_FIELDS {
            assert!(with(field(host, FieldKind::Text)).validate().is_err(), "{host} belongs to the host");
        }
        assert!(AccountSchema { sync: true, fields: vec![field("a", FieldKind::Text), field("a", FieldKind::Number)] }.validate().is_err(), "twice");
        assert!(with(field("", FieldKind::Text)).validate().is_err());
        assert!(with(field("a", FieldKind::Other("map".into()))).validate().is_err(), "an unknown kind cannot be drawn");
        assert!(with(field("a", FieldKind::Password)).validate().is_err());
        assert!(with(list(vec![])).validate().is_err(), "a list needs columns");
        assert!(with(list(vec![field("s", FieldKind::Secret)])).validate().is_err(), "a secret in a record would reach the file");
        assert!(with(list(vec![list(vec![field("x", FieldKind::Text)])])).validate().is_err(), "no list in a list");
        assert!(with(list(vec![field("x", FieldKind::Text), field("x", FieldKind::Text)])).validate().is_err());
        assert!(with(SchemaField { max_records: Some(0), ..list(vec![field("x", FieldKind::Text)]) }).validate().is_err());
        assert!(with(SchemaField { max_records: Some(MAX_RECORDS + 1), ..list(vec![field("x", FieldKind::Text)]) }).validate().is_err());
        assert!(with(SchemaField { fields: vec![field("x", FieldKind::Text)], ..field("a", FieldKind::Text) }).validate().is_err(), "columns on a text");
        assert!(with(SchemaField { label: "l".repeat(MAX_TEXT + 1), ..field("a", FieldKind::Text) }).validate().is_err());
        let many: Vec<SchemaField> = (0..=MAX_SMALL_LIST).map(|i| field(&format!("f{i}"), FieldKind::Text)).collect();
        assert!(AccountSchema { sync: true, fields: many }.validate().is_err());
    }

    // spec: EXT-104
    #[test]
    fn ext_104_a_row_action_names_columns_of_its_list_and_only_a_list_has_one() {
        let row_action = |params: &[(&str, &str)]| RowAction { action: "preview".into(), label: "Preview".into(), params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
        let list = |a: RowAction| SchemaField { row_action: Some(a), fields: vec![field("name", FieldKind::Text), field("search", FieldKind::Text)], ..field("queries", FieldKind::List) };
        let with = |f: SchemaField| AccountSchema { sync: true, fields: vec![f] };
        let good = with(list(row_action(&[("text", "search")])));
        good.validate().unwrap();
        let v = serde_json::to_value(&good).unwrap();
        assert_eq!(v["fields"][0]["row_action"], json!({"action": "preview", "label": "Preview", "params": {"text": "search"}}));
        assert_eq!(serde_json::from_value::<AccountSchema>(v).unwrap(), good);
        assert_eq!(with(list(row_action(&[("text", "gone")]))).validate().unwrap_err().field, "account_schema.queries.row_action.params.text", "a parameter names a column the list has");
        assert!(with(list(RowAction { action: String::new(), ..row_action(&[]) })).validate().is_err(), "an action has an id");
        assert!(with(list(RowAction { label: "l".repeat(MAX_TEXT + 1), ..row_action(&[]) })).validate().is_err());
        assert!(with(SchemaField { row_action: Some(row_action(&[])), ..field("a", FieldKind::Text) }).validate().is_err(), "a text has no row");
        assert!(serde_json::to_value(with(field("a", FieldKind::Text))).unwrap()["fields"][0].get("row_action").is_none(), "a manifest without one is unchanged on the wire");
    }

    fn credential() -> CredentialDecl {
        CredentialDecl { field: "token".into(), scheme: CredentialScheme::Token, user_field: None, hosts: vec!["zammad.example.org".into()], own_hosts: Default::default(), bearer_prefix: None }
    }

    // spec: EXT-094
    // spec: EXT-104
    #[test]
    fn ext_104_an_account_record_is_the_host_fields_and_the_schema_values_in_one_flat_object_and_is_checked() {
        let r: AccountRecord = serde_json::from_value(json!({"name": "Work", "url": "https://z.example", "folder": "Zammad", "max_file_mb": 25, "queries": [{"name": "a", "text": "*", "paused": false}]})).unwrap();
        assert_eq!((r.name.as_str(), r.url.as_str(), r.folder.as_str()), ("Work", "https://z.example", "Zammad"));
        assert_eq!(r.values.len(), 2, "the schema values are kept flat: {:?}", r.values);
        r.validate().unwrap();
        assert_eq!(serde_json::from_value::<AccountRecord>(serde_json::to_value(&r).unwrap()).unwrap(), r);
        assert_eq!(serde_json::to_value(AccountRecord::default()).unwrap(), json!({"name": "", "url": "", "folder": ""}));
        assert!(AccountRecord { url: "https://z/\n".into(), ..r.clone() }.validate().is_err());
        assert!(AccountRecord { name: "n".repeat(MAX_TEXT + 1), ..r.clone() }.validate().is_err());
        let mut big = r;
        big.values.insert("blob".into(), json!("x".repeat(MAX_RECORD_VALUES)));
        assert_eq!(big.validate().unwrap_err().field, "account.values");
    }

    #[test]
    fn ext_094_a_credential_declaration_names_field_scheme_and_hosts_and_round_trips() {
        let c = credential();
        c.validate().unwrap();
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v, json!({"field": "token", "scheme": "token", "hosts": ["zammad.example.org"]}));
        assert_eq!(serde_json::from_value::<CredentialDecl>(v).unwrap(), c);
        let basic: CredentialDecl = serde_json::from_value(json!({"field": "pw", "scheme": "basic", "user_field": "user", "more": 1})).unwrap();
        basic.validate().unwrap();
        assert!(basic.hosts.is_empty());
        let odd: CredentialDecl = serde_json::from_value(json!({"field": "pw", "scheme": "digest"})).unwrap();
        assert_eq!(odd.scheme, CredentialScheme::Other("digest".into()));
        assert_eq!((CredentialScheme::Bearer.as_str(), CredentialScheme::Token.as_str()), ("bearer", "token"));
    }

    // spec: EXT-094
    #[test]
    fn ext_094_a_credential_declaration_that_breaks_the_rules_is_refused() {
        assert!(CredentialDecl { field: String::new(), ..credential() }.validate().is_err());
        assert!(CredentialDecl { scheme: CredentialScheme::Other("digest".into()), ..credential() }.validate().is_err());
        assert!(CredentialDecl { scheme: CredentialScheme::Basic, ..credential() }.validate().is_err(), "basic needs a user field");
        assert!(CredentialDecl { user_field: Some("u".into()), ..credential() }.validate().is_err(), "token has no user");
        assert!(CredentialDecl { hosts: vec!["https://h/".into()], ..credential() }.validate().is_err());
        assert!(CredentialDecl { hosts: vec!["a b".into()], ..credential() }.validate().is_err());
        assert!(CredentialDecl { hosts: vec!["h".into(); MAX_SMALL_LIST + 1], ..credential() }.validate().is_err());
    }

    // spec: EXT-443
    #[test]
    fn ext_443_the_two_key_schemes_read_and_a_bearer_prefix_goes_only_with_auth_token() {
        let c: CredentialDecl = serde_json::from_value(json!({"field": "token", "scheme": "auth-token", "bearer_prefix": "nbt_"})).unwrap();
        c.validate().unwrap();
        assert_eq!((c.scheme.clone(), c.bearer_prefix.as_deref()), (CredentialScheme::AuthToken, Some("nbt_")));
        let key: CredentialDecl = serde_json::from_value(json!({"field": "key", "scheme": "api-key"})).unwrap();
        key.validate().unwrap();
        assert_eq!(key.scheme, CredentialScheme::ApiKey);
        assert!(serde_json::to_value(&key).unwrap().get("bearer_prefix").is_none());
        assert!(CredentialDecl { scheme: CredentialScheme::ApiKey, ..c.clone() }.validate().is_err());
        for bad in [String::new(), "a b".into(), "x".repeat(MAX_BEARER_PREFIX + 1)] {
            assert!(CredentialDecl { bearer_prefix: Some(bad), ..c.clone() }.validate().is_err());
        }
    }

    // spec: FRG-112
    #[test]
    fn frg_112_a_credential_may_map_the_host_of_the_address_to_the_host_of_the_server() {
        let c: CredentialDecl = serde_json::from_value(json!({"field": "token", "scheme": "bearer", "own_hosts": {"github.com": "api.github.com"}})).unwrap();
        c.validate().unwrap();
        assert_eq!(c.own_hosts.get("github.com").map(String::as_str), Some("api.github.com"));
        assert_eq!(serde_json::from_value::<CredentialDecl>(serde_json::to_value(&c).unwrap()).unwrap(), c);
        assert!(credential().own_hosts.is_empty() && serde_json::to_value(credential()).unwrap().get("own_hosts").is_none(), "none by default, and none written");
        for bad in ["https://api.github.com/", "a b", ""] {
            let mut d = credential();
            d.own_hosts.insert("github.com".into(), bad.into());
            assert!(d.validate().is_err(), "{bad:?}");
        }
    }
}
