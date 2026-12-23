//! The accounts of the add-ons (EXT-104), their credentials (EXT-094) and what the host announces (EXT-105): the file round
//! trip, what is kept for an add-on that is not installed, the checks, the form with its secrets, the grant and credentials of
//! each scheme, and a request of an add-on that gets its token from the host. Every add-on id here is the test's own, because the
//! pretend keyring is shared by the tests of a run.

use super::form::{CallSecret, Form};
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
use zeroize::Zeroizing;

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

// spec: EXT-104, ZAM-032
#[test]
fn ext_104_an_old_margin_days_value_in_an_account_breaks_neither_loading_nor_editing_nor_saving() {
    // an account of the first versions: the form had "Look back days", which is gone (#1094)
    let text = "[[addons.zammad.accounts]]\nid = \"Work\"\nname = \"Work\"\nurl = \"https://zammad.example\"\nfolder = \"Zammad-Tickets\"\nmargin_days = 14\nmax_file_mb = 10\n[[addons.zammad.accounts.queries]]\nname = \"vpn\"\ntext = \"tags:vpn\"\npaused = false\n";
    let (cfg, _) = Config::parse_text(text).unwrap();
    let manifest: Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the add-on reads");
    let schema = manifest.account_schema.clone().unwrap();
    // loading: the account reads, with the old value among its values, and passes the checks of the form
    let accounts = model::read(&cfg.addons, "zammad");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].values["margin_days"], json!(14));
    assert_eq!(accounts[0].problem(&schema, true, &[]), None);
    // editing: the form opens on it and has nothing to say against it (a stored token is kept)
    let form = Form::edit("zammad", &accounts[0]);
    assert_eq!(form.check(&manifest, &[]), None);
    // what travels to the add-on holds the old value, which it does not read: no age limit is made of it
    let record = crate::extension::app::target::record_of(&accounts[0], Some(&manifest));
    let settings = shale_addon_zammad::account::AccountConfig::from_json(&serde_json::to_value(&record).unwrap());
    assert_eq!((settings.max_age_days, settings.max_file_mb, settings.queries.len()), (0, 10, 1));
    // saving: the account is written and read again, the old value as unknown fields are kept
    let mut edited = accounts[0].clone();
    edited.name = "Support".into();
    let mut saved = Config { addons: cfg.addons.clone(), ..Config::default() };
    model::upsert(&mut saved.addons, "zammad", edited);
    let written = to_toml_with(&saved, &Registry::new());
    assert!(written.contains("margin_days = 14"), "{written}");
    let (back, _) = Config::parse_text(&written).unwrap();
    let read = model::read(&back.addons, "zammad");
    assert_eq!((read.len(), read[0].name.as_str(), read[0].values["queries"][0]["text"].clone()), (1, "Support", json!("tags:vpn")));
}

// spec: EXT-104, ZAM-015
#[test]
fn ext_104_the_answer_of_a_row_action_is_shown_only_for_the_row_and_the_account_as_they_were_asked() {
    use super::form::{row_params, RowState};
    let action = shale_source_protocol::RowAction { action: "preview".into(), label: "Preview".into(), params: [("text".to_string(), "text".to_string()), ("gone".to_string(), "nowhere".to_string())].into() };
    assert_eq!(row_params(&action, &json!({"name": "VPN", "text": "tags:vpn"})), json!({"text": "tags:vpn", "gone": null}), "a parameter is a column of the row; a column the row lacks is null");
    let mut form = Form::new_account("zammad", &schema());
    form.account.values.insert("queries".into(), json!([{"name": "VPN", "text": "tags:vpn"}]));
    let asked = form.asked(&action, "queries", 0);
    assert!(asked.is_some() && form.asked(&action, "queries", 1).is_none() && form.asked(&action, "nolist", 0).is_none());
    assert_eq!(form.row_state("queries", 0, asked.as_ref()), RowState::Idle, "nothing was pressed");
    form.fail_call("queries", 0, asked.clone().unwrap(), "Zammad cannot be reached".into());
    assert_eq!(form.row_state("queries", 0, asked.as_ref()), RowState::Said(Err("Zammad cannot be reached".into())));
    assert!(!form.poll_calls(), "nothing is on its way");
    // the text of the row changes: the answer was for another text, so it is not shown
    form.account.values.insert("queries".into(), json!([{"name": "VPN", "text": "tags:vpn OR tags:wlan"}]));
    assert_eq!(form.row_state("queries", 0, form.asked(&action, "queries", 0).as_ref()), RowState::Idle);
    // so does another value of the account (the age limit narrows what a preview counts)
    form.account.values.insert("queries".into(), json!([{"name": "VPN", "text": "tags:vpn"}]));
    assert_eq!(form.row_state("queries", 0, form.asked(&action, "queries", 0).as_ref()), RowState::Said(Err("Zammad cannot be reached".into())));
    form.account.values.insert("max_file_mb".into(), json!(99));
    assert_eq!(form.row_state("queries", 0, form.asked(&action, "queries", 0).as_ref()), RowState::Idle);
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
    let net = credential::net_account(addon, &token("token"), &a, None).unwrap();
    assert!(net.streams.is_none());
    let grant = &net.connect.grant;
    assert!(grant.is_own("helpdesk.example.com", 8443) && !grant.permits("helpdesk.example.com", 443), "the account's own server, at its port");
    assert!(grant.permits("cdn.example.org", 443) && !grant.is_own("cdn.example.org", 443), "a host of the manifest has no login");
    assert!(!grant.permits("evil.example", 443));
    match &net.connect.credentials {
        Credentials::Token(secret) => assert_eq!(secret().unwrap().as_str(), "s3cret"),
        other => panic!("{other:?}"),
    }
    match &credential::net_account(addon, &token("bearer"), &a, None).unwrap().connect.credentials {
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
    assert!(credential::net_account(addon, &basic, &a, None).unwrap_err().contains("no user"), "no user name");
    a.values.insert("user".into(), json!(" ann "));
    assert!(credential::net_account(addon, &basic, &a, None).unwrap_err().contains("no credential is stored"), "no password yet");
    assert!(crate::secrets::set_addon_secret(addon, "acct1", "password", "pw"));
    let made = credential::net_account(addon, &basic, &a, None).unwrap();
    match &made.connect.credentials {
        Credentials::Basic { user, password } => assert_eq!((user.as_str(), password.expose()), ("ann", "pw")),
        other => panic!("{other:?}"),
    }
    assert!(!format!("{:?}", made.connect).contains("pw\"") && !format!("{:?}", net.connect).contains("s3cret"), "no debug text holds a credential");
    // an address that is no address, and a scheme this Shale does not know
    a.url = "nonsense".into();
    assert!(credential::net_account(addon, &basic, &a, None).unwrap_err().contains("address"));
    let unknown = CredentialDecl { scheme: shale_source_protocol::CredentialScheme::Other("digest".into()), ..basic };
    assert!(credential::net_account(addon, &unknown, &account("acct1", "https://x.example"), None).unwrap_err().contains("digest"));
}

// spec: EXT-443, EXT-442
#[test]
fn ext_443_the_two_key_schemes_make_their_credentials_and_the_grant_keeps_the_path_of_the_address() {
    let a = account("acct443", "https://netbox.example.org/netbox/");
    let key = manifest("api-key").credential.unwrap();
    let made = credential::net_account("ext443", &key, &a, None).unwrap();
    assert!(matches!(made.connect.credentials, Credentials::ApiKey(_)));
    assert_eq!(made.connect.grant.base_path(), "/netbox");
    let mut token = manifest("auth-token").credential.unwrap();
    token.bearer_prefix = Some("nbt_".into());
    let made = credential::net_account("ext443", &token, &a, None).unwrap();
    assert!(matches!(&made.connect.credentials, Credentials::AuthToken { bearer_prefix: Some(p), .. } if p == "nbt_"));
}

// spec: FRG-112
#[test]
fn frg_112_the_own_server_of_an_account_is_the_host_the_manifest_maps_its_address_to() {
    let addon = "frg112";
    let mut decl = manifest("bearer").credential.unwrap();
    decl.own_hosts.insert("github.com".into(), "api.github.com".into());
    // the address github.com is served by api.github.com: that is the host that is the account's own, and so the one the login goes to
    let g = credential::grant(addon, &decl, &account("acct112", "https://GitHub.com/")).unwrap();
    assert!(g.is_own("api.github.com", 443) && !g.permits("github.com", 443), "only the API host");
    // another address is its own server as before, and so is an address with another port
    let g = credential::grant(addon, &decl, &account("acct112b", "https://git.example.org")).unwrap();
    assert!(g.is_own("git.example.org", 443) && !g.permits("api.github.com", 443));
    let g = credential::grant(addon, &decl, &account("acct112c", "https://github.com:8443")).unwrap();
    assert!(g.is_own("github.com", 8443) && !g.permits("api.github.com", 443), "the map is for port 443");
    // a manifest without the map keeps the address
    let plain = manifest("bearer").credential.unwrap();
    assert!(credential::grant(addon, &plain, &account("acct112d", "https://github.com")).unwrap().is_own("github.com", 443));
}

// spec: SEC-066, EXT-094
#[test]
fn sec_066_an_answer_to_the_question_extends_the_add_ons_approved_host_list() {
    let addon = "sec066ext";
    let a = account("acct994", "https://helpdesk.example.com/");
    let decl = manifest("token").credential.unwrap();
    let key = credential::redirect_key(addon, "acct994");
    assert!(!credential::grant(addon, &decl, &a).unwrap().permits("moved994.example", 443));
    crate::connector_hosts::allow_redirects(&key, &crate::http_curl::Origin::parse("https://moved994.example/").unwrap()).unwrap();
    let g = credential::grant(addon, &decl, &a).unwrap();
    assert!(g.permits("moved994.example", 443) && !g.is_own("moved994.example", 443) && g.permits("cdn.example.org", 443), "the manifest's hosts stay");
    assert!(g.check("evil.example", 443).unwrap_err().contains("manifest"));
    crate::connector_hosts::forget(&key).unwrap();
    assert!(!credential::grant(addon, &decl, &a).unwrap().permits("moved994.example", 443));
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
    let reg = registration(&addons, &[], addon, Some(&manifest("token")));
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

// spec: EXT-094
#[test]
fn ext_094_a_run_reads_the_secret_once_and_the_next_run_reads_the_changed_one() {
    let addon = "ext094run";
    let a = account("acct-run", "https://helpdesk.example.com/");
    let decl = manifest("token").credential.unwrap();
    assert!(crate::secrets::set_addon_secret(addon, "acct-run", "token", "first"));
    let lookups = || crate::secrets::addon_secret_lookups(addon, "acct-run", "token");
    let token_of = |build: &crate::extension::net::Builder| match build().unwrap().connect.credentials {
        Credentials::Token(secret) => secret().unwrap().to_string(),
        other => panic!("{other:?}"),
    };
    // a run that makes five requests: one lookup, and the secret retyped during the run is not used before the next one
    let run = credential::run_builder(addon, &decl, &a, None, None);
    assert_eq!(token_of(&run), "first");
    assert!(crate::secrets::set_addon_secret(addon, "acct-run", "token", "second"));
    for _ in 0..4 {
        assert_eq!(token_of(&run), "first");
    }
    assert_eq!(lookups(), 1, "the keyring is asked once for the run");
    // the next run asks again and gets the changed secret; the run before it is not asked again
    let next = credential::run_builder(addon, &decl, &a, None, None);
    assert_eq!(token_of(&next), "second");
    assert_eq!(token_of(&next), "second");
    assert_eq!(lookups(), 2, "two runs, two lookups");
    // the connection of the app's own host (not a run) still asks at each request
    let plain = credential::builder(addon, &decl, &a, None);
    assert_eq!(token_of(&plain), "second");
    assert_eq!(token_of(&plain), "second");
    assert_eq!(lookups(), 4);
    // a secret that is not there is an error in words, and is not kept as one
    crate::secrets::clear_addon_secret(addon, "acct-run", "token");
    let missing = credential::run_builder(addon, &decl, &a, None, None);
    match missing().unwrap().connect.credentials {
        Credentials::Token(secret) => assert!(secret().unwrap_err().contains("no credential is stored")),
        other => panic!("{other:?}"),
    }
    assert!(crate::secrets::set_addon_secret(addon, "acct-run", "token", "third"));
    assert_eq!(token_of(&missing), "third", "a failed lookup is asked again");
}

// spec: EXT-094
#[test]
fn ext_094_a_sync_run_of_many_http_requests_looks_the_token_up_once() {
    if !has_curl() {
        return;
    }
    let addon = "ext094runhttp";
    let (base, _server) = mock_http(3, |_m, _path, headers, _body| {
        assert!(headers.to_ascii_lowercase().contains("authorization: token token=tok-run"), "{headers}");
        (200, "{}".into())
    });
    let a = account("acct-runhttp", &base);
    let decl = manifest("token").credential.unwrap();
    assert!(crate::secrets::set_addon_secret(addon, "acct-runhttp", "token", "tok-run"));
    let net = Arc::new(NetService::new());
    net.set_built(std::collections::HashMap::from([("acct-runhttp".to_string(), credential::run_builder(addon, &decl, &a, None, None))]));
    let script = Script::new(&FEATURES);
    let host = testkit::host("ext094runhttp", &script, Some(net));
    host.set_accounts(HashSet::from(["acct-runhttp".to_string()]));
    let ask = json!({"send": {"method": "http/request", "params": {"account": "acct-runhttp", "method": "GET", "url": format!("{base}/api/v1/tickets")}}});
    for _ in 0..3 {
        let answer = testkit::invoke(&host, ask.clone());
        assert_eq!(answer["ok"]["status"], 200, "{answer}");
    }
    assert_eq!(crate::secrets::addon_secret_lookups(addon, "acct-runhttp", "token"), 1, "three requests of one run, one keyring lookup");
}

// spec: EXT-104, EXT-062
#[test]
fn ext_104_the_registration_lists_the_accounts_and_makes_a_connection_for_each_only_with_a_credential() {
    let mut addons = serde_json::Map::new();
    model::upsert(&mut addons, "zammad", account("a1", "https://one.example"));
    model::upsert(&mut addons, "zammad", account("a2", "https://two.example"));
    let with = registration(&addons, &[], "zammad", Some(&manifest("token")));
    assert_eq!(with.ids, ["a1", "a2"].iter().map(|s| s.to_string()).collect::<HashSet<_>>());
    assert_eq!(with.built.len(), 2);
    let mut plain = manifest("token");
    plain.credential = None;
    for m in [Some(&plain), None] {
        let r = registration(&addons, &[], "zammad", m);
        assert_eq!(r.ids.len(), 2, "the add-on still has its accounts");
        assert!(r.built.is_empty(), "and no connection: it declared no credential");
    }
    assert!(registration(&addons, &[], "nobody", Some(&plain)).ids.is_empty());
}

// spec: EXT-094, EXT-104, EXT-105
#[test]
fn ext_105_the_host_announces_the_features_it_serves_and_the_add_on_uses_the_ones_it_lists_too() {
    assert_eq!(FEATURES, ["credential-stored", "account-schema", "sync-confirm", "sync-pending"]);
    use shale_source_protocol::feature;
    let script = Script::new(&[&feature::V1_1[..], &[feature::SYNC_PENDING]].concat());
    let host = testkit::host("ext105hello", &script, None);
    host.ensure_started();
    wait_for("the hello", || host.negotiated().is_some());
    assert_eq!(host.negotiated().unwrap().features, FEATURES, "both sides list these four; the host serves no other feature here");
    let old = Script::new(&[]);
    let host = testkit::host("ext105old", &old, None);
    host.ensure_started();
    wait_for("the hello of an add-on that lists none", || host.negotiated().is_some());
    assert!(host.negotiated().unwrap().features.is_empty());
}

// spec: EXT-192, EXT-195
#[test]
fn ext_192_the_host_announces_the_calendar_features_to_an_add_on_that_offers_calendars_and_to_no_other() {
    let caldav: Manifest = toml::from_str(shale_addon_caldav::MANIFEST).unwrap();
    assert_eq!(family_features(Some(&caldav)), ["item-versions", "item-write", "collection-discovery"]);
    let zammad: Manifest = toml::from_str(shale_addon_zammad::MANIFEST).unwrap();
    assert!(family_features(Some(&zammad)).is_empty() && family_features(None).is_empty());
}

// ---------------------------------------------------------------- the logins registry (EXT-194)

fn login_manifest(id: &str) -> Manifest {
    serde_json::from_value(json!({
        "id": id, "version": "0.1.0", "protocol": {"min": "1.0", "max": "1.1"},
        "credential": {"field": "login", "scheme": "basic", "user_field": "login"},
        "account_schema": {"fields": [{"id": "login", "label": "Login", "kind": "login", "required": true}, {"id": "address", "label": "Address", "kind": "text"}]}
    }))
    .unwrap()
}

fn work_login(url: &str) -> crate::logins::Login {
    crate::logins::Login { id: "ext194-work".into(), name: "Work server".into(), url: url.into(), user: "ada".into() }
}

fn named_account(id: &str, login: &str) -> Account {
    let mut a = account(id, "");
    a.url.clear();
    a.values.insert("login".into(), json!(login));
    a
}

// spec: EXT-194, EXT-094
#[test]
fn ext_194_an_account_that_names_a_login_gets_the_same_grant_and_credentials_as_one_with_its_own_secret() {
    let addon = "ext194same";
    let login = work_login("https://dav.example.com:8443/");
    assert!(crate::logins::store(&login.id, "pw-login").is_ok());
    let basic: CredentialDecl = login_manifest(addon).credential.unwrap();
    // the account that names the login: its server and credentials are the login's
    let by_login = logins::resolve(&named_account("c1", &login.id), std::slice::from_ref(&login));
    let from_login = credential::net_account(addon, &basic, &by_login, Some(&login)).unwrap();
    // the account with its own address, user name and secret
    let mut own = account("c2", "https://dav.example.com:8443");
    own.values.insert("login".into(), json!("ada"));
    assert!(crate::secrets::set_addon_secret(addon, "c2", "login", "pw-login"));
    let from_own = credential::net_account(addon, &basic, &own, None).unwrap();
    for net in [&from_login, &from_own] {
        assert!(net.connect.grant.is_own("dav.example.com", 8443) && !net.connect.grant.permits("dav.example.com", 443), "the server of the login, at its port");
        match &net.connect.credentials {
            Credentials::Basic { user, password } => assert_eq!((user.as_str(), password.expose()), ("ada", "pw-login")),
            other => panic!("{other:?}"),
        }
    }
    // a login with no password stored, and a login with no user name (a server that needs none)
    crate::logins::clear(&login.id);
    assert!(credential::net_account(addon, &basic, &by_login, Some(&login)).unwrap_err().contains("no password is stored for the login"));
    let open = crate::logins::Login { user: String::new(), ..login.clone() };
    assert!(matches!(credential::net_account(addon, &basic, &by_login, Some(&open)).unwrap().connect.credentials, Credentials::None));
}

// spec: EXT-194, EXT-018, EXT-062
#[test]
fn ext_194_two_add_ons_share_one_login_and_neither_is_told_the_password_or_the_other() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http(2, |_m, _path, headers, _body| {
        assert!(headers.to_ascii_lowercase().contains("authorization: basic ywrhonb3"), "ada:pw-shared as Basic: {headers}");
        (200, "ok".into())
    });
    let login = work_login(&base);
    assert!(crate::logins::store(&login.id, "pw-shared").is_ok());
    let registry = vec![login.clone()];
    let mut addons = serde_json::Map::new();
    for id in ["ext194one", "ext194two"] {
        model::upsert(&mut addons, id, named_account("acct", &login.id));
        let manifest = login_manifest(id);
        let reg = registration(&addons, &registry, id, Some(&manifest));
        let net = Arc::new(NetService::new());
        net.set_built(reg.built);
        let script = Script::new(&FEATURES);
        let host = testkit::host(id, &script, Some(net));
        host.set_accounts(reg.ids);
        let ask = json!({"send": {"method": "http/request", "params": {"account": "acct", "method": "GET", "url": format!("{base}/cal/")}}});
        let answer = testkit::invoke(&host, ask);
        assert_eq!(answer["ok"]["status"], 200, "{answer}");
        // what the add-on is told of the account: the login's id and name and its address, never the password
        let record = crate::extension::app::target::record_of(&logins::resolve(&model::read(&addons, id)[0], &registry), Some(&manifest));
        let told = serde_json::to_string(&record).unwrap();
        assert!(told.contains("ext194-work") && told.contains("Work server") && told.contains(&base), "{told}");
        assert!(!told.contains("pw-shared") && !answer.to_string().contains("pw-shared") && !script.everything().contains("pw-shared"), "the add-on never sees the password");
    }
    assert_eq!(model::read(&addons, "ext194one").len() + model::read(&addons, "ext194two").len(), 2, "each add-on has only its own account");
    assert_eq!(logins::users_of(&addons, &login.id).len(), 2);
    crate::logins::clear(&login.id);
}

// spec: EXT-194
#[test]
fn ext_194_the_form_of_an_account_with_a_login_needs_the_login_and_neither_an_address_nor_a_secret_of_its_own() {
    let manifest = login_manifest("ext194form");
    assert!(form::secret_fields(&manifest).is_empty(), "the credential is the login's: nothing to type");
    let schema = manifest.account_schema.clone().unwrap();
    let mut form = Form::new_account("ext194form", &schema);
    form.account.name = "Calendars".into();
    assert_eq!(form.check(&manifest, &[]).as_deref(), Some("Login is required."), "no address and no secret is asked for, the login is");
    form.account.values.insert("login".into(), json!("ext194-work"));
    assert_eq!(form.check(&manifest, &[]), None);
    form.account.values.insert("login".into(), json!(5));
    assert!(form.check(&manifest, &[]).unwrap().contains("login of the list"));
}

// ---------------------------------------------------------------- the calls of the account form (EXT-390)

// spec: EXT-390, EXT-042
#[test]
fn ext_390_a_call_of_the_form_uses_the_typed_secret_or_the_stored_one_of_an_unchanged_address_and_otherwise_starts_nothing() {
    let (m, addon) = (manifest("token"), "ext390secret");
    // a new account with nothing typed: the missing field is named
    let mut new = Form::new_account(addon, &schema());
    new.account.url = "https://x.example".into();
    assert_eq!(new.call_secret(&m, &[]), Err("Token or password is required.".to_string()));
    new.secrets.insert("token".into(), Secret::new(""));
    assert!(new.call_secret(&m, &[]).is_err(), "a blank field is not typed");
    // the typed secret, for a new account too
    new.secrets.insert("token".into(), Secret::new("tok-typed"));
    assert_eq!(new.call_secret(&m, &[]), Ok(CallSecret::Typed(Secret::new("tok-typed"))));
    // a saved account whose address is as it was saved (a slash at the end is no change): the stored one
    let mut saved = Form::edit(addon, &account("acct-390", "https://x.example/"));
    assert_eq!(saved.call_secret(&m, &[]), Ok(CallSecret::Stored));
    saved.account.url = "https://x.example".into();
    assert_eq!(saved.call_secret(&m, &[]), Ok(CallSecret::Stored));
    // the address changed and nothing typed: nothing is started, the stored secret is never for another server (EXT-042)
    saved.account.url = "https://other.example".into();
    assert_eq!(saved.call_secret(&m, &[]), Err("The address changed: type the token or password again.".to_string()));
    // (a secret typed for another field of the form is not the credential's)
    saved.secrets.insert("api_key".into(), Secret::new("not-the-token"));
    assert!(saved.call_secret(&m, &[]).is_err());
    // typed for the changed address: the typed one
    saved.secrets.insert("token".into(), Secret::new("tok-new"));
    assert_eq!(saved.call_secret(&m, &[]), Ok(CallSecret::Typed(Secret::new("tok-new"))));
    // an add-on with no credential has nothing to connect with
    let mut plain = manifest("token");
    plain.credential = None;
    assert!(saved.call_secret(&plain, &[]).unwrap_err().contains("no credential"));
    // the scheme `basic` takes the typed password too (the user name is the account's)
    let basic = manifest("basic");
    let mut with_password = Form::new_account(addon, &basic.account_schema.clone().unwrap());
    with_password.secrets.insert("password".into(), Secret::new("pw-typed"));
    assert_eq!(with_password.call_secret(&basic, &[]), Ok(CallSecret::Typed(Secret::new("pw-typed"))));
}

// spec: EXT-390, EXT-194
#[test]
fn ext_390_a_call_of_an_account_with_a_login_needs_the_login_chosen_in_the_form_and_no_secret() {
    let manifest = login_manifest("ext390login");
    let schema = manifest.account_schema.clone().unwrap();
    let login = work_login("https://dav.example.com");
    let mut form = Form::new_account("ext390login", &schema);
    assert_eq!(form.call_secret(&manifest, std::slice::from_ref(&login)), Err("Login is required.".to_string()), "none chosen is said");
    form.account.values.insert("login".into(), json!("gone"));
    assert_eq!(form.call_secret(&manifest, std::slice::from_ref(&login)), Err("Login is required.".to_string()), "a login the registry lacks is none");
    form.account.values.insert("login".into(), json!(login.id));
    assert_eq!(form.call_secret(&manifest, std::slice::from_ref(&login)), Ok(CallSecret::Login), "the login the form has chosen, no secret to type");
}

// spec: EXT-390
#[test]
fn ext_390_the_address_of_a_call_is_checked_the_way_saving_checks_it_but_a_missing_name_or_folder_does_not_block() {
    let m = manifest("token");
    let mut f = Form::new_account("ext390url", &schema());
    assert!(f.call_problem(&m).unwrap().starts_with("The address"), "an add-on with a credential needs the address of its server");
    f.account.url = "not an address".into();
    assert!(f.call_problem(&m).unwrap().starts_with("The address"));
    f.account.url = "https://x.example".into();
    assert_eq!(f.account.name, "", "no name yet");
    f.account.folder = "../out".into();
    assert_eq!(f.call_problem(&m), None, "a call needs neither a name nor a folder");
    assert!(f.check(&m, &[]).is_some(), "saving still checks them");
    // an account that names a login has the login's address: none of its own to check
    let by_login = login_manifest("ext390url");
    assert_eq!(Form::new_account("ext390url", &by_login.account_schema.clone().unwrap()).call_problem(&by_login), None);
}

// spec: EXT-390, EXT-094
#[test]
fn ext_390_a_run_made_with_a_typed_secret_uses_it_for_every_scheme_and_never_asks_the_keyring() {
    let addon = "ext390run";
    let mut a = account("acct-390run", "https://helpdesk.example.com/");
    a.values.insert("user".into(), json!("ann"));
    let typed = || Some(Zeroizing::new("typed-390".to_string()));
    for scheme in ["token", "bearer"] {
        let decl = manifest(scheme).credential.unwrap();
        let built = credential::run_builder(addon, &decl, &a, None, typed())().unwrap();
        match built.connect.credentials {
            Credentials::Token(secret) | Credentials::Bearer(secret) => assert_eq!(secret().unwrap().as_str(), "typed-390", "{scheme}"),
            other => panic!("{other:?}"),
        }
    }
    let decl = manifest("basic").credential.unwrap();
    match credential::run_builder(addon, &decl, &a, None, typed())().unwrap().connect.credentials {
        Credentials::Basic { user, password } => assert_eq!((user.as_str(), password.expose()), ("ann", "typed-390")),
        other => panic!("{other:?}"),
    }
    for field in ["token", "password"] {
        assert_eq!(crate::secrets::addon_secret_lookups(addon, "acct-390run", field), 0, "{field}: the keyring was not asked");
    }
}
