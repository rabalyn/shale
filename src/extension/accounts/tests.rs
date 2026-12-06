//! The accounts of the add-ons (EXT-104), their credentials (EXT-094) and what the host announces (EXT-105): the file round
//! trip, what is kept for an add-on that is not installed, the checks, the form with its secrets, the grant and credentials of
//! each scheme, and a request of an add-on that gets its token from the host. Every add-on id here is the test's own, because the
//! pretend keyring is shared by the tests of a run.

use super::form::Form;
use super::testkit::{self, wait_for, Script};
use super::*;
use crate::config::text::to_toml_with;
use crate::config::Config;
use crate::connect::Credentials;
use crate::extension::net::NetService;
use crate::http_curl::tests::{has_curl, mock_http};
use crate::registry::Registry;
use crate::secret::Secret;
use serde_json::json;
use shale_source_protocol::{AccountSchema, CredentialDecl};
use std::sync::Arc;

fn manifest(scheme: &str) -> Manifest {
    let credential = if scheme == "basic" { json!({"field": "password", "scheme": "basic", "user_field": "user"}) } else { json!({"field": "token", "scheme": scheme, "hosts": ["cdn.example.org"]}) };
    serde_json::from_value(json!({
        "id": "zammad", "version": "0.1.0", "protocol": {"min": "1.0", "max": "1.1"},
        "credential": credential,
        "account_schema": {"fields": [
            {"id": "queries", "label": "Queries", "kind": "list", "max_records": 3, "fields": [
                {"id": "name", "label": "Name", "kind": "text", "required": true},
                {"id": "text", "label": "Search", "kind": "text"},
                {"id": "paused", "label": "Paused", "kind": "checkbox"}]},
            {"id": "max_file_mb", "label": "Biggest file", "kind": "number", "default": 25},
            {"id": "api_key", "label": "Key", "kind": "secret"}
        ]}
    }))
    .unwrap()
}

fn schema() -> AccountSchema {
    manifest("token").account_schema.unwrap()
}

fn account(id: &str, url: &str) -> Account {
    let mut a = Account::new(&AccountSchema::default());
    a.id = id.to_string();
    a.name = format!("Account {id}");
    a.url = url.to_string();
    a
}

// spec: EXT-104, EXT-048
#[test]
fn ext_104_accounts_round_trip_through_the_settings_file_with_a_list_of_records_and_no_secret() {
    let schema = schema();
    let mut a = Account::new(&schema);
    a.name = "Support".into();
    a.url = "https://helpdesk.example.com".into();
    a.folder = "tickets/support".into();
    a.sync_hours = 3;
    a.sync_on_start = false;
    a.values.insert("queries".into(), json!([{"name": "VPN", "text": "tags:vpn", "paused": false}, {"name": "Open", "text": "state.name:open", "paused": true}]));
    a.values.insert("max_file_mb".into(), json!(40));
    assert!(!a.values.contains_key("api_key"), "a secret field is not a value of the account");
    assert_eq!(a.values["max_file_mb"], json!(40));
    let mut cfg = Config::default();
    model::upsert(&mut cfg.addons, "zammad", a.clone());
    let text = to_toml_with(&cfg, &Registry::new());
    for line in ["[[addons.zammad.accounts]]", "[[addons.zammad.accounts.queries]]", "name = \"VPN\"", "folder = \"tickets/support\"", "sync_hours = 3", "sync_on_start = false"] {
        assert!(text.lines().any(|l| l == line), "{line:?} is not in\n{text}");
    }
    assert!(text.contains("# The accounts of the extension, one [[addons.<id>.accounts]]") && text.contains("# Hours between two syncs of this account"), "the file describes the fields: {text}");
    assert!(!text.contains("Not known to this version of Shale"), "every field of an account is described: {text}");
    let (back, _) = Config::parse_text(&text).unwrap();
    assert_eq!(model::read(&back.addons, "zammad"), vec![a.clone()], "what was written reads back, queries and all");
    // an account of the same id is replaced, another is added, and one goes
    let mut b = account("b2", "https://two.example.com");
    model::upsert(&mut cfg.addons, "zammad", b.clone());
    a.name = "Renamed".into();
    model::upsert(&mut cfg.addons, "zammad", a.clone());
    let all = model::read(&cfg.addons, "zammad");
    assert_eq!(all.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Renamed", "Account b2"]);
    b.name = "Account b2".into();
    assert!(model::remove(&mut cfg.addons, "zammad", &b.id) && !model::remove(&mut cfg.addons, "zammad", &b.id));
    assert!(model::remove(&mut cfg.addons, "zammad", &a.id));
    assert!(!cfg.addons["zammad"].as_object().unwrap().contains_key(model::KEY), "no account: no list in the file");
    assert!(model::read(&Default::default(), "nobody").is_empty());
}

// spec: EXT-104, EXT-050
#[test]
fn ext_104_the_table_of_an_add_on_that_is_not_installed_and_what_cannot_be_read_are_kept() {
    let text = "[addons.gone]\nx = 1\n[[addons.gone.accounts]]\nid = \"a1\"\nname = \"Old\"\nfuture = 5\n[[addons.gone.accounts]]\nname = \"no id\"\n[addons.other]\ny = 2\n";
    let (cfg, _) = Config::parse_text(text).unwrap();
    let read = model::read(&cfg.addons, "gone");
    assert_eq!(read.len(), 1, "an entry with no id is not an account to draw");
    assert_eq!(read[0].values["future"], json!(5), "a field of a newer version is kept in the account");
    // not installed: written back unchanged
    let written = to_toml_with(&cfg, &Registry::new());
    assert_eq!(Config::parse_text(&written).unwrap().0.addons, cfg.addons);
    // an edit keeps the entry that cannot be read, the unknown field, the rest of the table and the other tables
    let mut addons = cfg.addons.clone();
    let mut edited = read[0].clone();
    edited.name = "New".into();
    model::upsert(&mut addons, "gone", edited);
    let list = addons["gone"]["accounts"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|v| v["name"] == "no id" && v.get("id").is_none()));
    assert!(list.iter().any(|v| v["name"] == "New" && v["future"] == 5));
    assert_eq!(addons["gone"]["x"], json!(1));
    assert_eq!(addons["other"], cfg.addons["other"]);
    assert!(model::remove(&mut addons, "gone", "a1"));
    assert_eq!(addons["gone"]["accounts"].as_array().unwrap().len(), 1, "the unreadable entry stays when the account goes");
    // no account and no table: nothing is made
    let mut empty = serde_json::Map::new();
    model::write(&mut empty, "nobody", &[]);
    assert!(empty.is_empty());
}

// spec: EXT-104
#[test]
fn ext_104_the_checks_say_what_is_wrong_in_words() {
    let schema = schema();
    let mut a = Account::new(&schema);
    assert_eq!(a.problem(&schema, true, &[]).as_deref(), Some("The account needs a name."));
    a.name = "A".into();
    assert!(a.problem(&schema, true, &[]).unwrap().starts_with("The address"), "an add-on with a credential needs the address of its server");
    assert_eq!(a.problem(&schema, false, &[]), None, "an address is optional for an add-on that has no credential");
    a.url = "https://x.example".into();
    assert_eq!(a.problem(&schema, true, &[]), None);
    a.url = "not an address".into();
    assert!(a.problem(&schema, false, &[]).unwrap().starts_with("The address"), "an address that is typed is checked");
    a.url = "https://x.example".into();
    for bad in ["../x", "/abs", "C:\\x"] {
        a.folder = bad.into();
        assert!(a.problem(&schema, true, &[]).unwrap().starts_with("The folder"), "{bad}");
    }
    a.folder = "tickets/support".into();
    let other = account("o", "https://o.example");
    let mut same = other.clone();
    same.name = "a".into();
    assert_eq!(a.problem(&schema, true, &[&same]).as_deref(), Some("Another account has this name."), "a name is used once, in any case");
    assert_eq!(a.problem(&schema, true, &[&other]), None);
    a.sync_hours = model::MAX_SYNC_HOURS + 1;
    assert!(a.problem(&schema, true, &[]).unwrap().contains("at most"));
    a.sync_hours = 1;
    a.values.insert("queries".into(), json!([{"name": "1"}, {"name": "2"}, {"name": "3"}, {"name": "4"}]));
    assert_eq!(a.problem(&schema, true, &[]).as_deref(), Some("Queries holds at most 3 entries."));
    a.values.insert("queries".into(), json!([{"name": "ok"}, {"name": " "}]));
    assert_eq!(a.problem(&schema, true, &[]).as_deref(), Some("Queries, entry 2: Name is required."));
    a.values.insert("queries".into(), json!(["not a record"]));
    assert!(a.problem(&schema, true, &[]).unwrap().contains("is not a record"));
    a.values.insert("queries".into(), json!([{"name": "ok", "paused": true}]));
    a.values.insert("max_file_mb".into(), json!("many"));
    assert_eq!(a.problem(&schema, true, &[]).as_deref(), Some("Biggest file must be a number."));
    a.values.insert("max_file_mb".into(), json!(25));
    assert_eq!(a.problem(&schema, true, &[]), None);
}

// spec: EXT-104, EXT-094
#[test]
fn ext_104_the_form_keeps_a_secret_in_the_keyring_and_the_account_never_holds_it() {
    let (m, addon) = (manifest("token"), "ext104form");
    let mut f = Form::new_account(addon, &schema());
    f.account.name = "A".into();
    f.account.url = "https://x.example".into();
    f.save(&m, &[], || {});
    assert_eq!(f.problem.as_deref(), Some("Token or password is required."));
    assert!(!f.busy() && f.poll().is_none(), "nothing started");
    f.secrets.insert("token".into(), Secret::new("tok-SECRET-104"));
    f.secrets.insert("stray".into(), Secret::new("not-a-field-of-the-add-on"));
    f.save(&m, &[], || {});
    assert!(f.problem.is_none());
    let mut saved = None;
    wait_for("the keyring step", || {
        saved = f.poll();
        saved.is_some() || f.problem.is_some()
    });
    let account = saved.expect("the account is saved");
    assert_eq!(crate::secrets::addon_secret(addon, &account.id, "token").unwrap().expose(), "tok-SECRET-104", "under shale-addon/<id>/<account>/token");
    assert!(crate::secrets::addon_secret(addon, &account.id, "stray").is_none(), "only the fields the manifest names are kept");
    assert!(!account.to_value().to_string().contains("tok-SECRET-104"), "the account that goes to the file has no secret");
    // an edit: a blank secret keeps the stored one; a changed address needs the secret again
    let mut e = Form::edit(addon, &account);
    assert_eq!(e.check(&m, &[]), None);
    e.account.url = "https://other.example".into();
    assert_eq!(e.check(&m, &[]).as_deref(), Some("The address changed: type the token or password again."));
    e.secrets.insert("token".into(), Secret::new("tok-new"));
    assert_eq!(e.check(&m, &[]), None);
    // the same name as another account of the add-on is refused
    let mut again = Form::new_account(addon, &schema());
    again.account.name = account.name.to_uppercase();
    again.account.url = "https://x.example".into();
    again.secrets.insert("token".into(), Secret::new("t"));
    assert_eq!(again.check(&m, &[account]).as_deref(), Some("Another account has this name."));
}

// spec: EXT-104, EXT-094
#[test]
fn ext_104_without_a_keyring_the_secret_is_refused_in_words_and_kept_nowhere() {
    crate::secrets::pretend_no_keyring(true);
    let refused = credential::store("ext104nokeyring", "acct", "token", "x");
    crate::secrets::pretend_no_keyring(false);
    assert!(refused.unwrap_err().contains("no system keyring"));
    assert!(crate::secrets::addon_secret("ext104nokeyring", "acct", "token").is_none());
    assert!(credential::store("ext104nokeyring", "acct", "token", "x").is_ok());
    credential::clear("ext104nokeyring", "acct", &["token".to_string()]);
    assert!(crate::secrets::addon_secret("ext104nokeyring", "acct", "token").is_none(), "removing an account clears its entries");
}

// spec: EXT-094, EXT-042
#[test]
fn ext_094_the_grant_and_the_credentials_follow_the_declared_scheme() {
    let addon = "ext094scheme";
    let mut a = account("acct1", "https://helpdesk.example.com:8443/");
    assert!(crate::secrets::set_addon_secret(addon, "acct1", "token", "s3cret"));
    let token = |scheme: &str| manifest(scheme).credential.unwrap();
    let net = credential::net_account(addon, &token("token"), &a).unwrap();
    assert!(net.streams.is_none());
    let grant = &net.connect.grant;
    assert!(grant.is_own("helpdesk.example.com", 8443) && !grant.permits("helpdesk.example.com", 443), "the account's own server, at its port");
    assert!(grant.permits("cdn.example.org", 443) && !grant.is_own("cdn.example.org", 443), "a host of the manifest has no login");
    assert!(!grant.permits("evil.example", 443));
    match &net.connect.credentials {
        Credentials::Token(secret) => assert_eq!(secret().unwrap().as_str(), "s3cret"),
        other => panic!("{other:?}"),
    }
    match &credential::net_account(addon, &token("bearer"), &a).unwrap().connect.credentials {
        Credentials::Bearer(secret) => assert_eq!(secret().unwrap().as_str(), "s3cret"),
        other => panic!("{other:?}"),
    }
    // the secret is asked for at each request: a new one is used, and a removed one is an error in words
    crate::secrets::set_addon_secret(addon, "acct1", "token", "renewed");
    match &net.connect.credentials {
        Credentials::Token(secret) => assert_eq!(secret().unwrap().as_str(), "renewed"),
        other => panic!("{other:?}"),
    }
    crate::secrets::clear_addon_secret(addon, "acct1", "token");
    match &net.connect.credentials {
        Credentials::Token(secret) => assert!(secret().unwrap_err().contains("no credential is stored")),
        other => panic!("{other:?}"),
    }
    // basic: the user name is a field of the account, the password the stored secret
    let basic: CredentialDecl = manifest("basic").credential.unwrap();
    assert!(credential::net_account(addon, &basic, &a).unwrap_err().contains("no user"), "no user name");
    a.values.insert("user".into(), json!(" ann "));
    assert!(credential::net_account(addon, &basic, &a).unwrap_err().contains("no credential is stored"), "no password yet");
    assert!(crate::secrets::set_addon_secret(addon, "acct1", "password", "pw"));
    let made = credential::net_account(addon, &basic, &a).unwrap();
    match &made.connect.credentials {
        Credentials::Basic { user, password } => assert_eq!((user.as_str(), password.expose()), ("ann", "pw")),
        other => panic!("{other:?}"),
    }
    assert!(!format!("{:?}", made.connect).contains("pw\"") && !format!("{:?}", net.connect).contains("s3cret"), "no debug text holds a credential");
    // an address that is no address, and a scheme this Shale does not know
    a.url = "nonsense".into();
    assert!(credential::net_account(addon, &basic, &a).unwrap_err().contains("address"));
    let unknown = CredentialDecl { scheme: shale_source_protocol::CredentialScheme::Other("digest".into()), ..basic };
    assert!(credential::net_account(addon, &unknown, &account("acct1", "https://x.example")).unwrap_err().contains("digest"));
}

// spec: EXT-094, EXT-062, EXT-018
#[test]
fn ext_094_an_http_request_of_the_add_on_gets_the_token_added_by_the_host_and_the_add_on_never_sees_it() {
    if !has_curl() {
        return;
    }
    let addon = "ext094http";
    let (base, _server) = mock_http(1, |_m, path, headers, _body| {
        assert!(headers.to_ascii_lowercase().contains("authorization: token token=tok-ext094"), "{headers}");
        assert_eq!(path, "/api/v1/users/me");
        (200, "{\"login\":\"ann\"}".into())
    });
    let mut addons = serde_json::Map::new();
    model::upsert(&mut addons, addon, account("acct-http", &base));
    assert!(crate::secrets::set_addon_secret(addon, "acct-http", "token", "tok-ext094"));
    let reg = registration(&addons, addon, Some(&manifest("token")));
    let net = Arc::new(NetService::new());
    net.set_built(reg.built);
    let script = Script::new(&FEATURES);
    let host = testkit::host("ext094http", &script, Some(net));
    host.set_accounts(reg.ids);
    let ask = |account: &str| json!({"send": {"method": "http/request", "params": {"account": account, "method": "GET", "url": format!("{base}/api/v1/users/me")}}});
    let answer = testkit::invoke(&host, ask("acct-http"));
    assert_eq!(answer["ok"]["status"], 200, "{answer}");
    assert_eq!(crate::encoding::base64_decode(answer["ok"]["body_base64"].as_str().unwrap().as_bytes()), b"{\"login\":\"ann\"}");
    assert!(!answer.to_string().contains("tok-ext094") && !script.everything().contains("tok-ext094"), "the add-on never saw the token");
    // the token is gone from the keyring: an error in words, nothing was sent
    crate::secrets::clear_addon_secret(addon, "acct-http", "token");
    let answer = testkit::invoke(&host, ask("acct-http"));
    assert!(answer["error"]["message"].as_str().unwrap().contains("no credential is stored"), "{answer}");
    // an account the host has no connection for
    let answer = testkit::invoke(&host, ask("ghost"));
    assert!(answer["error"]["message"].as_str().unwrap().contains("no connection"), "{answer}");
}

// spec: EXT-104, EXT-062
#[test]
fn ext_104_the_registration_lists_the_accounts_and_makes_a_connection_for_each_only_with_a_credential() {
    let mut addons = serde_json::Map::new();
    model::upsert(&mut addons, "zammad", account("a1", "https://one.example"));
    model::upsert(&mut addons, "zammad", account("a2", "https://two.example"));
    let with = registration(&addons, "zammad", Some(&manifest("token")));
    assert_eq!(with.ids, ["a1", "a2"].iter().map(|s| s.to_string()).collect::<HashSet<_>>());
    assert_eq!(with.built.len(), 2);
    let mut plain = manifest("token");
    plain.credential = None;
    for m in [Some(&plain), None] {
        let r = registration(&addons, "zammad", m);
        assert_eq!(r.ids.len(), 2, "the add-on still has its accounts");
        assert!(r.built.is_empty(), "and no connection: it declared no credential");
    }
    assert!(registration(&addons, "nobody", Some(&plain)).ids.is_empty());
}

// spec: EXT-094, EXT-104, EXT-105
#[test]
fn ext_105_the_host_announces_the_features_it_serves_and_the_add_on_uses_the_ones_it_lists_too() {
    assert_eq!(FEATURES, ["credential-stored", "account-schema", "sync-confirm"]);
    let script = Script::new(&shale_source_protocol::feature::V1_1);
    let host = testkit::host("ext105hello", &script, None);
    host.ensure_started();
    wait_for("the hello", || host.negotiated().is_some());
    assert_eq!(host.negotiated().unwrap().features, FEATURES, "both sides list these three; the host serves no other feature of 1.1 here");
    let old = Script::new(&[]);
    let host = testkit::host("ext105old", &old, None);
    host.ensure_started();
    wait_for("the hello of an add-on that lists none", || host.negotiated().is_some());
    assert!(host.negotiated().unwrap().features.is_empty());
}
