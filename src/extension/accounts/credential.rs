//! The credentials of an add-on's accounts are the host's (EXT-094, EXT-018): the secret is in the keyring under
//! `shale-addon/<id>/<account>/<field>` (`secrets/addon.rs`), and the add-on gets only `{"stored": true}` for it. From the
//! manifest's `credential` the host makes the account's [`Grant`] (its own server, from the account's address, and the hosts
//! of the manifest) and its [`Credentials`] (`Token token=`, `Bearer` or `Basic`, asked for at each request, so a secret that
//! the person typed again is used at once) and hands them to the connection service of that add-on (EXT-062).

use super::model::Account;
use crate::connect::{ConnectAccount, Credentials, Grant};
use crate::extension::net::{Builder, NetAccount};
use crate::logins::Login;
use shale_source_protocol::{CredentialDecl, CredentialScheme};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// What a request says when the keyring has no secret for the account.
const NOT_STORED: &str = "no credential is stored for this account: type it again in Settings → Add-ons";

/// What a request says when the keyring has no password for the login the account names (EXT-194).
const LOGIN_NOT_STORED: &str = "no password is stored for the login of this account: type it again in Settings → Add-ons → Logins";

/// Keeps `value` as the secret `field` of account `account` of add-on `addon`, or says why not: a keyring that is not there or
/// refuses it is told, and the value is then kept nowhere (never in a file, EXT-104). Blocking: a keyring may ask for a
/// password.
pub fn store(addon: &str, account: &str, field: &str, value: &str) -> Result<(), String> {
    if crate::secrets::set_addon_secret(addon, account, field, value) {
        return Ok(());
    }
    Err(if crate::secrets::keyring_available() {
        "The system keyring did not take the secret (was the unlock refused?), so it was not saved.".to_string()
    } else {
        "There is no system keyring on this computer, so the secret was not saved: add-on secrets are never written to a file.".to_string()
    })
}

/// Removes every secret of account `account` at once: the keyring entries of `fields` (a chat account that signs out or is forgotten, which are the person's own acts). An account of an add-on that is
/// removed in the settings is not removed with this but noted (`secrets::leaving::Leaving::note_addon_account`), and its entries go once the settings file holds the accounts without it (CFG-096, #1547).
pub fn clear(addon: &str, account: &str, fields: &[String]) {
    for f in fields {
        crate::secrets::clear_addon_secret(addon, account, f);
    }
}

type TokenSource = Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>;

/// The secret of one run of an add-on's request chain (a sync, an action), kept in memory only (EXT-094): the first request of the run
/// reads the keyring, the others of the run reuse it, and it is zeroed when the run's connection service is dropped (SEC-017). It is
/// never written anywhere and never sent to the add-on.
#[derive(Default)]
struct RunSecret(Mutex<Option<Zeroizing<String>>>);

impl RunSecret {
    /// A run whose secret is `secret` from the start: the one the person typed in the form (EXT-390), never read from the keyring.
    fn preset(secret: Zeroizing<String>) -> RunSecret {
        RunSecret(Mutex::new(Some(secret)))
    }

    /// The secret: the one this run has read already, else the one the keyring has now (and kept for the rest of the run).
    fn get(&self, addon: &str, account: &str, field: &str) -> Result<Zeroizing<String>, String> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(secret) = kept.as_ref() {
            return Ok(secret.clone());
        }
        let secret = lookup(addon, account, field)?;
        *kept = Some(secret.clone());
        Ok(secret)
    }
}

fn lookup(addon: &str, account: &str, field: &str) -> Result<Zeroizing<String>, String> {
    crate::secrets::addon_secret(addon, account, field).map(|s| Zeroizing::new(s.expose().to_string())).ok_or_else(|| NOT_STORED.to_string())
}

/// The secret asked for at each request, or, with a `run`, read once for that run.
fn token_source(addon: &str, account: &str, field: &str, run: Option<Arc<RunSecret>>) -> TokenSource {
    let (addon, account, field) = (addon.to_string(), account.to_string(), field.to_string());
    match run {
        Some(run) => Arc::new(move || run.get(&addon, &account, &field)),
        None => Arc::new(move || lookup(&addon, &account, &field)),
    }
}

/// The key the person's answers about redirects of an add-on's account are kept under (`connector_hosts`, SEC-066).
pub fn redirect_key(addon: &str, account: &str) -> String {
    format!("{}{addon}/{account}", crate::connector_hosts::EXTENSION_KEY_PREFIX)
}

/// The address of the account's own server (FRG-112): the account's address, or `https://` and the host that the manifest's `own_hosts` maps the host of
/// the address to (the forge `github.com` is served by `api.github.com`), when the address is that host at port 443.
fn own_address(decl: &CredentialDecl, base: &str) -> String {
    let mapped = crate::http_curl::Origin::parse(base).ok().filter(|o| o.port == 443).and_then(|o| decl.own_hosts.iter().find(|(from, _)| from.eq_ignore_ascii_case(&o.host)).map(|(_, to)| to.clone()));
    match mapped {
        Some(host) => format!("https://{host}"),
        None => base.to_string(),
    }
}

/// The grant of an account: its own server (the host and port of its address), the hosts of the manifest's credential and the
/// hosts the person approved for it when a redirect asked (the question extends this list, SEC-066); none of them gets a
/// login (EXT-042).
pub fn grant(addon: &str, decl: &CredentialDecl, account: &Account) -> Result<Grant, String> {
    let name = if account.name.trim().is_empty() { account.id.as_str() } else { account.name.trim() };
    let key = redirect_key(addon, &account.id);
    let address = own_address(decl, &account.base());
    let mut grant = Grant::new().named(name).keyed(&key).own_url(&address).map_err(|e| format!("the address of the account: {e}"))?.below(&address);
    for host in &decl.hosts {
        grant = grant.extra(host, &[443]);
    }
    Ok(grant.approved(&crate::connector_hosts::approved(&key)))
}

/// What the connection service needs for `account` of add-on `addon` (EXT-062): the grant and the credentials the manifest declares.
/// `login` is the login of the registry that the account names (EXT-194, `logins::login_of`): the account's server is then the login's (its `url`
/// is already, `logins::resolve`) and a `Basic` credential is the login's user name and the password of the keyring entry `shale/login/<id>`,
/// exactly as for the account's own secret; a login with no user name is a server that needs none. `Basic` reads its password from the keyring
/// now, so this runs on the thread that answers a request, not the UI's.
pub fn net_account(addon: &str, decl: &CredentialDecl, account: &Account, login: Option<&Login>) -> Result<NetAccount, String> {
    net_account_for(addon, decl, account, login, None)
}

/// `net_account`, with the account's own secret read once for the run `run` stands for, or at each request without one.
fn net_account_for(addon: &str, decl: &CredentialDecl, account: &Account, login: Option<&Login>, run: Option<&Arc<RunSecret>>) -> Result<NetAccount, String> {
    let grant = grant(addon, decl, account)?;
    let credentials = match (&decl.scheme, login) {
        (CredentialScheme::Basic, Some(login)) if login.user.trim().is_empty() => Credentials::None,
        (CredentialScheme::Basic, Some(login)) => {
            let password = crate::logins::secret(&login.id).ok_or(LOGIN_NOT_STORED)?;
            Credentials::Basic { user: login.user.trim().to_string(), password }
        }
        (CredentialScheme::Token, _) => Credentials::Token(token_source(addon, &account.id, &decl.field, run.cloned())),
        (CredentialScheme::Bearer, _) => Credentials::Bearer(token_source(addon, &account.id, &decl.field, run.cloned())),
        (CredentialScheme::Basic, None) => {
            let user_field = decl.user_field.as_deref().ok_or("the manifest's basic credential names no user field")?;
            let user = account.values.get(user_field).and_then(|v| v.as_str()).map(str::trim).filter(|u| !u.is_empty()).ok_or_else(|| format!("the account has no {user_field}"))?;
            let password = match run {
                Some(run) => crate::secret::Secret::new(run.get(addon, &account.id, &decl.field)?.as_str()),
                None => crate::secrets::addon_secret(addon, &account.id, &decl.field).ok_or(NOT_STORED)?,
            };
            Credentials::Basic { user: user.to_string(), password }
        }
        (CredentialScheme::ApiKey, _) => Credentials::ApiKey(token_source(addon, &account.id, &decl.field, run.cloned())),
        (CredentialScheme::AuthToken, _) => Credentials::AuthToken { secret: token_source(addon, &account.id, &decl.field, run.cloned()), bearer_prefix: decl.bearer_prefix.clone() },
        (CredentialScheme::Other(s), _) => return Err(format!("the credential scheme {s:?} is not one this Shale knows")),
    };
    Ok(NetAccount { connect: ConnectAccount { grant, credentials }, streams: None })
}

/// The service's maker of the account's connection: `net_account` when a request names it. `login` is the registry's login the account names, as it is
/// now; a login that was edited reaches the add-on's next requests through a new registration (`accounts::registration`).
pub fn builder(addon: &str, decl: &CredentialDecl, account: &Account, login: Option<Login>) -> Builder {
    let (addon, decl, account) = (addon.to_string(), decl.clone(), account.clone());
    Arc::new(move || net_account(&addon, &decl, &account, login.as_ref()))
}

/// The service's maker of the connection for one run of the add-on's request chain (a sync, an action; `RunCall`): as [`builder`], but the account's secret is
/// read from the keyring once, by the run's first request, and kept in memory for the rest of the run (EXT-094). It goes with the maker, so
/// when the run ends and its service is dropped the secret is zeroed; a secret typed again during a run is used from the next run on. With a `typed` secret
/// (a call of the account form, EXT-390) the run uses it for the account's address and never asks the keyring.
pub fn run_builder(addon: &str, decl: &CredentialDecl, account: &Account, login: Option<Login>, typed: Option<Zeroizing<String>>) -> Builder {
    let (addon, decl, account, run) = (addon.to_string(), decl.clone(), account.clone(), Arc::new(typed.map_or_else(RunSecret::default, RunSecret::preset)));
    Arc::new(move || net_account_for(&addon, &decl, &account, login.as_ref(), Some(&run)))
}
