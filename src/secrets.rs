//! Account secrets (CalDAV calendar passwords, mail, social, git, XWiki and Matrix) in the system keyring instead of the settings file.
//!
//! On Linux the Secret Service (GNOME Keyring, KWallet, KeePassXC …) is used through the
//! `secret-tool` program; the password goes to it on standard input, never on the command line.
//! On macOS the Keychain (`keychain.rs`) and on Windows the Credential Manager (`wincred.rs`) hold them.
//! One entry per account (server + user name), shared by all calendars of that account.
//! Where no keyring is available at all the password stays in the settings file, which only its
//! owner can read. Where there is a keyring that refuses (the unlock prompt was cancelled) the
//! password is never written to the file: it is kept in memory for this run and the person is
//! told once (`take_notices`).
//!
//! The secrets of mail, social, CalDAV and Matrix accounts are entries of the namespaced layer
//! `shale-addon/<addon-id>/<account>/<name>` (`addon.rs`, EXT-049), under the addon id `shale`; an entry
//! of an earlier version (`shale-mail`, `shale-social`, `shale-caldav`, `shale-matrix`) is found and moved
//! when it is read. Only the host reads them (EXT-018).
//!
//! Mail accounts (`mail_secret`, `set_mail_secret`, `clear_mail_secret`) keep one entry per
//! account id and kind (password, later an OAuth2 refresh token). They never go to the settings
//! file: without a keyring the caller has to ask again.
//!
//! In memory, the password of a [`PasswordAccount`] (today the CalDAV calendars of `calendar/passwords.rs`)
//! always holds the real password: `load_passwords` fills it in after reading the settings, `for_file`
//! takes it out again before writing them. This module knows no calendar type (EXT-040).
//!
//! Every secret handed out here is a [`Secret`] (locked, zeroed on drop, SEC-016). The bytes that
//! go to `secret-tool` and come back from it are zeroed after use (SEC-017); the pipes and the
//! keyring process itself are out of reach (SEC-020).

use crate::http_curl;
use crate::secret::Secret;
use eframe::egui;
use std::collections::HashMap;
use std::sync::Mutex;

/// An entry of a settings list that carries the password of a server account (the CalDAV calendars).
/// Several entries of one account (same server, same user name) share one keyring entry.
pub trait PasswordAccount: Clone {
    /// The server address, the user name and the password of the entry, or `None` when it has no login
    /// (a local file, say).
    fn login(&mut self) -> Option<(&str, &str, &mut Secret)>;
}

/// The account an entry belongs to: (server, user name). None without a user name.
fn account_of(url: &str, username: &str) -> Option<(String, String)> {
    if username.is_empty() {
        return None;
    }
    let o = http_curl::Origin::parse(url).ok()?;
    Some((format!("{}://{}:{}", o.scheme, o.host, o.port), username.to_string()))
}

/// Keyring application name of CalDAV passwords.
const CALDAV: &str = "shale-caldav";
/// Keyring application name of mail account secrets.
const MAIL: &str = "shale-mail";
/// Keyring application name of social account secrets: calendars, mail and social accounts never see each other's entries.
const SOCIAL: &str = "shale-social";
/// Keyring application name of git tokens (the sync wizard, SYNC-053): their own entries too.
const GIT: &str = "shale-git";
/// Keyring application name of the Paperless-ngx token (`dms/`, DMS-011): its own entries too.
const PAPERLESS: &str = "shale-paperless";
/// Keyring application name of Matrix accounts (`matrix/`, CHAT-005, CHAT-230): their own entries too.
#[cfg(feature = "matrix")]
const MATRIX: &str = "shale-matrix";

/// What a mail account secret is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MailSecret {
    Password,
    /// The OAuth2 refresh token (`mail/oauth.rs`).
    RefreshToken,
    /// The OAuth2 client secret, for providers that want one from desktop apps.
    ClientSecret,
}

impl MailSecret {
    fn name(self) -> &'static str {
        match self {
            MailSecret::Password => "password",
            MailSecret::RefreshToken => "refresh-token",
            MailSecret::ClientSecret => "client-secret",
        }
    }
}

/// The secret of a mail account, if the keyring has it.
pub fn mail_secret(account_id: &str, kind: MailSecret) -> Option<Secret> {
    let (name, old) = mail_name(account_id, kind)?;
    addon::get(&name, Some(old.legacy()))
}

/// Put a mail account secret into the keyring. False if that did not work (no keyring, or the
/// unlock was refused): the secret is then not saved anywhere.
pub fn set_mail_secret(account_id: &str, kind: MailSecret, secret: &str) -> bool {
    mail_name(account_id, kind).is_some_and(|(name, old)| addon::put(&name, Some(old.legacy()), secret))
}

/// Remove a mail account secret (the account was deleted).
pub fn clear_mail_secret(account_id: &str, kind: MailSecret) {
    if let Some((name, old)) = mail_name(account_id, kind) {
        addon::remove(&name, Some(old.legacy()));
    }
}

// ---------------------------------------------------------------- the namespaced names (EXT-049)

/// The name an entry had before the namespaced layer (`addon.rs`): the keyring triple.
struct OldName<'a>(&'a str, &'a str, &'a str);

impl OldName<'_> {
    fn legacy(&self) -> addon::Legacy<'_> {
        addon::Legacy { app: self.0, server: self.1, user: self.2 }
    }
}

/// The new name of a secret of a built-in source: addon id `shale`, the account made of the kind
/// of source and what names the account there, and the name of the secret.
fn core_name(account: String, name: &str) -> Option<addon::Name> {
    addon::Name::new(crate::registry::CORE, &account, name).ok()
}

fn mail_name(account_id: &str, kind: MailSecret) -> Option<(addon::Name, OldName<'_>)> {
    Some((core_name(format!("mail:{account_id}"), kind.name())?, OldName(MAIL, account_id, kind.name())))
}

/// The server and the user (or handle) are told apart by the length of the server, as in `names.rs`.
fn social_name<'a>(server: &'a str, handle: &'a str) -> Option<(addon::Name, OldName<'a>)> {
    Some((core_name(format!("social:{}:{server}:{handle}", server.len()), "secret")?, OldName(SOCIAL, server, handle)))
}

fn caldav_name<'a>(server: &'a str, user: &'a str) -> Option<(addon::Name, OldName<'a>)> {
    Some((core_name(format!("caldav:{}:{server}:{user}", server.len()), "password")?, OldName(CALDAV, server, user)))
}

#[cfg(feature = "matrix")]
fn matrix_name(account_id: &str, kind: MatrixSecret) -> Option<(addon::Name, OldName<'_>)> {
    Some((core_name(format!("matrix:{account_id}"), kind.name())?, OldName(MATRIX, account_id, kind.name())))
}

/// A map of per-run secret state. In the app one process-wide map; in tests one per test thread, so
/// that a test's `for_file` (which removes the keyring entries of accounts it was not given) cannot
/// remove an account another test, running at the same time in the same process, has set up
/// (raba/shale#659).
type Accounts = Option<HashMap<(String, String), Secret>>;

#[cfg(not(test))]
macro_rules! per_run {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        static $name: PerRun = PerRun(Mutex::new(None));
    };
}
#[cfg(test)]
macro_rules! per_run {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        static $name: PerRun = PerRun(|| {
            thread_local! { static MAP: &'static Mutex<Accounts> = Box::leak(Box::new(Mutex::new(None))); }
            MAP.with(|m| *m)
        });
    };
}

#[cfg(not(test))]
struct PerRun(Mutex<Accounts>);
#[cfg(not(test))]
impl PerRun {
    fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Accounts>> {
        self.0.lock()
    }
}
#[cfg(test)]
struct PerRun(fn() -> &'static Mutex<Accounts>);
#[cfg(test)]
impl PerRun {
    fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'static, Accounts>> {
        (self.0)().lock()
    }
}

per_run! {
    /// Passwords this run knows to be in the keyring (read from or written to it).
    IN_KEYRING
}
per_run! {
    /// Accounts whose password the keyring refused this run (e.g. the unlock prompt was cancelled):
    /// not asked again until the password changes, so saving the settings doesn't keep prompting.
    REFUSED
}
per_run! {
    /// Passwords that came out of the settings file of an earlier version and are still only there.
    /// If the keyring refuses them they must stay in the file: it is the only copy.
    IN_FILE
}
/// Messages for the person, shown by the app as toasts (taken with `take_notices`).
static NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());
per_run! {
    /// Secrets of social accounts the keyring refused: kept for this run only.
    SOCIAL_SESSION
}

per_run! {
    /// Tokens of Paperless servers the keyring refused or that there is no keyring for: kept for this run only. The token is
    /// never written to a settings file, which travels with the vault (DMS-011).
    PAPERLESS_SESSION
}

/// Tests: every notice ever given, which app frames never take (headless app tests running at
/// the same time empty `NOTICES` with `take_notices`, raba/shale#80).
#[cfg(test)]
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn notice(msg: String) {
    #[cfg(test)]
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).push(msg.clone());
    NOTICES.lock().unwrap_or_else(|e| e.into_inner()).push(msg);
    // a keyring that refuses a secret is found on a job's thread as often as on the window's (PERF-024)
    crate::jobs::wake_window();
}

/// What the person has to be told about secrets that could not be saved (each only once).
pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut *NOTICES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn known() -> impl std::ops::DerefMut<Target = Accounts> {
    IN_KEYRING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fill in the passwords of calendars whose settings entry has none (they are in the keyring).
pub fn load_passwords<T: PasswordAccount>(sources: &mut [T]) {
    let mut cache: HashMap<(String, String), Option<Secret>> = HashMap::new();
    for s in sources.iter_mut() {
        let Some((url, user, password)) = s.login() else { continue };
        let Some(acct) = account_of(url, user) else { continue };
        if !password.is_empty() {
            // from the file of an earlier version: it stays there until a keyring has taken it
            IN_FILE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(acct, password.clone());
            continue;
        }
        let found = cache.entry(acct.clone()).or_insert_with(|| caldav_name(&acct.0, &acct.1).and_then(|(name, old)| addon::get(&name, Some(old.legacy())))).clone();
        if let Some(p) = found {
            known().get_or_insert_with(HashMap::new).insert(acct, p.clone());
            *password = p;
        }
    }
}

/// The calendars as they go into the settings file. Keyring entries of accounts that are no
/// longer used are removed.
///
/// What happens to a password in memory (SEC-011):
///
/// | keyring                | password                  | settings file | memory | the person is told         |
/// |------------------------|---------------------------|---------------|--------|----------------------------|
/// | none on this system    | any                       | has it        | has it | no (documented, owner-only)|
/// | takes it               | any (also from the file)  | empty         | has it | no                         |
/// | refuses (unlock denied)| new or changed this run   | empty         | has it | once: not saved, asked again |
/// | refuses (unlock denied)| from the file, unchanged  | keeps it      | has it | no (nothing was lost)      |
///
/// A password is never dropped when it exists nowhere else: a refused password that was already
/// in the file stays there; one that was never saved stays in memory for this run.
pub fn for_file<T: PasswordAccount>(sources: &[T]) -> Vec<T> {
    let mut out = sources.to_vec();
    let mut used = std::collections::HashSet::new();
    let mut k = known();
    let map = k.get_or_insert_with(HashMap::new);
    for s in out.iter_mut() {
        let Some((url, user, password)) = s.login() else { continue };
        let Some(acct) = account_of(url, user) else { continue };
        used.insert(acct.clone());
        if password.is_empty() {
            continue;
        }
        let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
        let refused = refused.get_or_insert_with(HashMap::new);
        let mut in_file = IN_FILE.lock().unwrap_or_else(|e| e.into_inner());
        let in_file = in_file.get_or_insert_with(HashMap::new);
        let stored = map.get(&acct) == Some(password)
            || (refused.get(&acct) != Some(password) && {
                let ok = caldav_name(&acct.0, &acct.1).is_some_and(|(name, old)| addon::put(&name, Some(old.legacy()), password.expose()));
                if ok {
                    map.insert(acct.clone(), password.clone());
                    refused.remove(&acct);
                } else if backend::available() {
                    refused.insert(acct.clone(), password.clone());
                    if in_file.get(&acct) != Some(password) {
                        notice(format!("The password of the calendar account “{}” could not be saved in the system keyring, so it was not saved at all. You will be asked for it again the next time Shale starts.", acct.1));
                    }
                }
                ok
            });
        if stored {
            in_file.remove(&acct);
            password.clear();
        } else if backend::available() && in_file.get(&acct) != Some(password) {
            // the keyring is there but refused: never write it to the file
            password.clear();
        }
    }
    let unused: Vec<(String, String)> = map.keys().filter(|a| !used.contains(*a)).cloned().collect();
    for a in unused {
        if let Some((name, old)) = caldav_name(&a.0, &a.1) {
            addon::remove(&name, Some(old.legacy()));
        }
        map.remove(&a);
    }
    out
}

/// Is there a keyring to keep mail passwords in? (Without one they are asked for per session.)
pub fn keyring_available() -> bool {
    backend::available()
}

// ---------------------------------------------------------------- social accounts (Mastodon / Bluesky)

/// The access token (Mastodon) or app password (Bluesky) of a social account, from the keyring.
/// `server` is the account's server address as stored in `social::Account::server`.
pub fn social_lookup(server: &str, handle: &str) -> Option<Secret> {
    let (name, old) = social_name(server, handle)?;
    addon::get(&name, Some(old.legacy()))
}

/// Put the secret of a social account into the keyring. False when no keyring works (the caller
/// then keeps it in the owner-only settings file, see `social_store_or_keep`).
pub fn social_store(server: &str, handle: &str, secret: &str) -> bool {
    social_name(server, handle).is_some_and(|(name, old)| addon::put(&name, Some(old.legacy()), secret))
}

/// Remove the secret of a social account from the keyring (when the account is removed).
pub fn social_clear(server: &str, handle: &str) {
    if let Some((name, old)) = social_name(server, handle) {
        addon::remove(&name, Some(old.legacy()));
    }
}

/// What goes into the settings file for the secret: empty when the keyring has it now; the
/// secret itself (the file is readable only by its owner) when there is no keyring at all; empty
/// again when there is a keyring that refused it: the secret is then kept for this run only and
/// the person is told once (SEC-011).
pub fn social_store_or_keep(server: &str, handle: &str, secret: &Secret) -> Secret {
    if social_store(server, handle, secret.expose()) {
        return Secret::default();
    }
    if !backend::available() {
        return secret.clone();
    }
    SOCIAL_SESSION.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert((server.to_string(), handle.to_string()), secret.clone());
    notice(format!("The sign-in of “{handle}” could not be saved in the system keyring, so it was not saved at all. You will have to sign in again the next time Shale starts."));
    Secret::default()
}

/// Move a secret that an earlier version left in the settings file to the keyring. It leaves the
/// file only when the keyring has it (read back); otherwise it stays, as it is the only copy.
pub fn social_move_to_keyring(server: &str, handle: &str, in_file: &mut Secret) {
    if !in_file.is_empty() && backend::available() && social_store(server, handle, in_file.expose()) {
        in_file.clear();
    }
}

/// The secret of a social account: from the keyring, else the one kept for this run, else the one
/// in the settings file.
pub fn social_secret(server: &str, handle: &str, from_file: &Secret) -> Secret {
    social_lookup(server, handle).or_else(|| SOCIAL_SESSION.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&(server.to_string(), handle.to_string())).cloned())).unwrap_or_else(|| from_file.clone())
}

// ---------------------------------------------------------------- Paperless-ngx (DMS-011)

/// The API token of a Paperless server, from the keyring. `server` is the base address of the vault's server.
pub fn paperless_lookup(server: &str) -> Option<Secret> {
    backend::lookup(PAPERLESS, server, "token")
}

/// Put the token of a Paperless server into the keyring. False when no keyring works.
pub fn paperless_store(server: &str, secret: &str) -> bool {
    backend::store(PAPERLESS, server, "token", secret)
}

/// Remove the token of a Paperless server from the keyring and from this run's memory.
pub fn paperless_clear(server: &str) {
    backend::clear(PAPERLESS, server, "token");
    if let Some(m) = PAPERLESS_SESSION.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(&(server.to_string(), "token".to_string()));
    }
}

/// Keep a new token: in the keyring; when there is none, or it refuses, for this run only and the person is told. It never
/// goes to a settings file (the vault's settings travel with the vault, DMS-011). True when the keyring has it.
pub fn paperless_save(server: &str, secret: &Secret) -> bool {
    if paperless_store(server, secret.expose()) {
        return true;
    }
    PAPERLESS_SESSION.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert((server.to_string(), "token".to_string()), secret.clone());
    notice("The token of the Paperless server could not be saved in the system keyring, so it was not saved at all. You will have to enter it again the next time Shale starts.".to_string());
    false
}

/// The token of a Paperless server: from the keyring, else the one kept for this run.
pub fn paperless_secret(server: &str) -> Option<Secret> {
    paperless_lookup(server).or_else(|| PAPERLESS_SESSION.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&(server.to_string(), "token".to_string())).cloned()))
}

// ---------------------------------------------------------------- git tokens (the sync wizard)

/// The personal access token for a git server and user name, from the keyring (SYNC-053). `server`
/// is `https://host[:port]` (`git::credentials::server_key`). Without a keyring: None.
pub fn git_token(server: &str, user: &str) -> Option<Secret> {
    backend::lookup(GIT, server, user)
}

/// Put a git token into the keyring and read it back. False when no keyring works: the token is then
/// not kept anywhere (no settings file, no `.git/config`, SYNC-053).
pub fn git_token_store(server: &str, user: &str, token: &str) -> bool {
    backend::store(GIT, server, user, token)
}

// ---------------------------------------------------------------- Matrix accounts

/// What of a Matrix account is in the keyring (CHAT-230).
#[cfg(feature = "matrix")]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatrixSecret {
    /// The passphrase of the account's encrypted store (random, made at sign-in).
    StoreKey,
    /// The access token and the refresh token of the session, as one JSON text.
    Tokens,
}

#[cfg(feature = "matrix")]
impl MatrixSecret {
    fn name(self) -> &'static str {
        match self {
            MatrixSecret::StoreKey => "store-key",
            MatrixSecret::Tokens => "tokens",
        }
    }
}

/// A secret of a Matrix account (`account_id` is Shale's own id of it, not the Matrix user id), if the keyring has it.
#[cfg(feature = "matrix")]
pub fn matrix_secret(account_id: &str, kind: MatrixSecret) -> Option<Secret> {
    let (name, old) = matrix_name(account_id, kind)?;
    addon::get(&name, Some(old.legacy()))
}

/// Put a secret of a Matrix account into the keyring and read it back. False when that did not work: the
/// secret is then not kept anywhere (never in a settings file).
#[cfg(feature = "matrix")]
pub fn set_matrix_secret(account_id: &str, kind: MatrixSecret, secret: &str) -> bool {
    matrix_name(account_id, kind).is_some_and(|(name, old)| addon::put(&name, Some(old.legacy()), secret))
}

/// Remove a secret of a Matrix account (the account was signed out or forgotten).
#[cfg(feature = "matrix")]
pub fn clear_matrix_secret(account_id: &str, kind: MatrixSecret) {
    if let Some((name, old)) = matrix_name(account_id, kind) {
        addon::remove(&name, Some(old.legacy()));
    }
}

// ---------------------------------------------------------------- the secrets of add-ons (EXT-094, EXT-104)

/// The secret `field` of account `account` of add-on `addon` (`shale-addon/<addon>/<account>/<field>`, EXT-049), if the
/// keyring has it. Only the host reads it (EXT-018): it goes onto a connection, never to the add-on.
pub fn addon_secret(addon: &str, account: &str, field: &str) -> Option<Secret> {
    addon::get(&addon::Name::new(addon, account, field).ok()?, None)
}

/// Put the secret `field` of an add-on's account into the keyring (read back). False when that did not work (no keyring,
/// the unlock was refused, or a name that is not valid): the secret is then not kept anywhere, never in a file (EXT-104).
pub fn set_addon_secret(addon: &str, account: &str, field: &str, secret: &str) -> bool {
    addon::Name::new(addon, account, field).is_ok_and(|name| addon::put(&name, None, secret))
}

/// Moves the secret an older Shale kept for an account of what is an add-on now (EXT-108): the entry `shale-addon/<addon>/<account>/<field>`
/// if it is there already; else the old entry of the keyring (`legacy_app`, `legacy_server`, `legacy_user`), which the keyring layer writes
/// under the new name, reads back and only then clears; else `in_file`, the secret the settings file held when there was no keyring, which
/// goes into the new entry. Nothing to move (no old entry, an empty `in_file`) is no error. `Err` says why the old data stays for a later try.
pub fn move_legacy_addon_secret(addon: &str, account: &str, field: &str, legacy_app: &str, legacy_server: &str, legacy_user: &str, in_file: &str) -> Result<(), String> {
    let name = addon::Name::new(addon, account, field).map_err(|e| format!("the secret of the account \u{201c}{account}\u{201d} has no valid keyring name: {e}"))?;
    let legacy = addon::Legacy { app: legacy_app, server: legacy_server, user: legacy_user };
    if addon::get(&name, Some(legacy)).is_some() || in_file.is_empty() {
        return Ok(());
    }
    if addon::put(&name, Some(legacy), in_file) {
        return Ok(());
    }
    Err(format!("the secret of the account \u{201c}{account}\u{201d} could not be saved in the system keyring"))
}

// ---------------------------------------------------------------- the logins registry (EXT-194)

/// Keyring application name of the passwords of the logins registry (`shale/login/<id>`, `logins.rs`): the server of the entry is the login's id.
const LOGIN_APP: &str = "shale/login";
/// The name of the one secret of a login.
const LOGIN_FIELD: &str = "password";

/// The password of login `id` (`shale/login/<id>`), if the keyring has it. Only the host reads it (EXT-018, EXT-194): it goes onto a connection of
/// whichever add-on's account names the login, never to an add-on.
pub fn login_secret(id: &str) -> Option<Secret> {
    (!id.is_empty()).then(|| backend::lookup(LOGIN_APP, id, LOGIN_FIELD)).flatten()
}

/// Put the password of login `id` into the keyring (read back). False when that did not work (no keyring, or the unlock was refused): the password
/// is then not kept anywhere, never in a file.
pub fn set_login_secret(id: &str, password: &str) -> bool {
    !id.is_empty() && backend::store(LOGIN_APP, id, LOGIN_FIELD, password)
}

/// Remove the password of login `id` (the login was removed).
pub fn clear_login_secret(id: &str) {
    if !id.is_empty() {
        backend::clear(LOGIN_APP, id, LOGIN_FIELD);
    }
}

/// Moves the password of a CalDAV calendar of an older Shale to the login `login` (EXT-196): `in_memory` is what the settings hold for it now (the
/// keyring's entry `shale-caldav` of the calendar's server and user read in, EXT-049, or the settings file's own); without it the old entry is read
/// (the namespaced name, then `shale-caldav`). The login's entry is written and read back, and only then the old entries are cleared, so a keyring
/// that refuses the new entry keeps the password where it was. A login that has its password already is left as it is. Nothing to move (a calendar
/// that needs no password) is no error. `Err` says why the old data stays for a later try.
pub fn move_caldav_password_to_login(url: &str, user: &str, in_memory: &str, login: &str) -> Result<(), String> {
    let acct = account_of(url, user);
    let old = || acct.as_ref().and_then(|(server, user)| caldav_name(server, user));
    let password: Option<Secret> = if in_memory.is_empty() { old().and_then(|(name, legacy)| addon::get(&name, Some(legacy.legacy()))) } else { Some(Secret::new(in_memory)) };
    let Some(password) = password.filter(|p| !p.is_empty()) else { return Ok(()) };
    if login_secret(login).is_none() && !set_login_secret(login, password.expose()) {
        return Err(format!("the password of the login \u{201c}{login}\u{201d} could not be saved in the system keyring"));
    }
    if login_secret(login).as_ref().map(Secret::expose) != Some(password.expose()) {
        return Err(format!("the login \u{201c}{login}\u{201d} has another password in the system keyring than the calendar had; the calendar keeps its own"));
    }
    if let Some((name, legacy)) = old() {
        addon::remove(&name, Some(legacy.legacy()));
    }
    if let Some(acct) = &acct {
        // (the run's memory of the entry goes with it, so saving the settings does not write it again)
        known().get_or_insert_with(HashMap::new).remove(acct);
    }
    Ok(())
}

/// Puts an entry under any name into the pretend keyring and reads one: how the tests set up and look at the entry an older Shale made.
#[cfg(test)]
pub fn raw_store_for_test(app: &str, server: &str, user: &str, secret: &str) -> bool {
    backend::store(app, server, user, secret)
}

#[cfg(test)]
pub fn raw_lookup_for_test(app: &str, server: &str, user: &str) -> Option<Secret> {
    backend::lookup(app, server, user)
}

/// Remove the secret `field` of an add-on's account (the account was removed).
pub fn clear_addon_secret(addon: &str, account: &str, field: &str) {
    if let Ok(name) = addon::Name::new(addon, account, field) {
        addon::remove(&name, None);
    }
}

// ---------------------------------------------------------------- password fields and the key recording

thread_local! {
    /// Frames left in which a password field counts as being on screen (SEC-009). The window's
    /// drawing and its input hook run on the same thread.
    static SECRET_ON_SCREEN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}
/// A field that was on screen a moment ago still counts: the last keys can arrive after it is gone.
const SECRET_FRAMES: u8 = 3;

/// The one way to show a password field. The text box hides what is typed and edits the locked
/// [`Secret`] buffer directly, the key recording (`ShaleApp::log_input`) writes nothing while any
/// such field is on screen, and the field's undo history is emptied every frame: egui keeps plain
/// text copies of the field there (SEC-015). A test refuses `.password(true)` anywhere else, so a
/// new password field cannot forget this. `hint` is the grey text of an empty field (may be empty).
pub fn password_edit(ui: &mut egui::Ui, secret: &mut Secret, hint: &str, width: f32) -> egui::Response {
    SECRET_ON_SCREEN.with(|c| c.set(SECRET_FRAMES));
    let mut edit = egui::TextEdit::singleline(secret).desired_width(width);
    if !hint.is_empty() {
        edit = edit.hint_text(hint);
    }
    let response = ui.add(edit.password(true));
    if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), response.id) {
        state.clear_undoer();
        state.store(ui.ctx(), response.id);
    }
    response
}

/// Called once per frame by the key recording: is (or was just) a password field on screen?
pub fn secret_field_shown() -> bool {
    SECRET_ON_SCREEN.with(|c| {
        let n = c.get();
        c.set(n.saturating_sub(1));
        n > 0
    })
}

/// Where passwords end up, for the settings dialog. Says so when secrets could not be locked
/// into memory (they are then only wiped when dropped, SEC-018).
#[cfg(test)] // until a form that takes a password says where it is kept (the CalDAV form that did is the add-on's now)
pub fn where_stored() -> String {
    let base = if backend::available() { format!("Passwords are kept in {}.", store_name()) } else { no_keyring_text().to_string() };
    if crate::secret::lock_failures() > 0 {
        format!("{base} The system would not lock typed passwords into memory ({}), so they could end up in swap; use encrypted swap.", crate::secret::LOCK_LIMIT)
    } else {
        base
    }
}

/// What the settings dialog calls the store of this system (SEC-003).
#[cfg(test)] // until a form that takes a password says where it is kept (the CalDAV form that did is the add-on's now)
fn store_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "the macOS Keychain"
    } else if cfg!(windows) {
        "the Windows Credential Manager"
    } else {
        "the system keyring"
    }
}

/// What the settings dialog says when the system's store cannot be used (SEC-003, SEC-021).
#[cfg(test)] // until a form that takes a password says where it is kept (the CalDAV form that did is the add-on's now)
fn no_keyring_text() -> &'static str {
    if cfg!(target_os = "linux") {
        "No system keyring found (install secret-tool / libsecret to use one): passwords are stored in the settings file, readable only by you."
    } else if cfg!(target_os = "macos") {
        "The macOS Keychain cannot be reached: passwords are stored in the settings file, readable only by you."
    } else if cfg!(windows) {
        "The Windows Credential Manager cannot be used: passwords are stored in the settings file, readable only by you."
    } else {
        "This system has no keyring support in Shale: passwords are stored in the settings file, readable only by you."
    }
}

#[cfg(all(target_os = "linux", not(test)))]
mod backend {
    use crate::secret::Secret;
    use std::io::{Read, Write};
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    use zeroize::Zeroizing;

    /// The attribute list, after `--` so a value that starts with a dash (a user or server name)
    /// is never taken for an option of `secret-tool` (SEC-049).
    fn attrs<'a>(app: &'a str, server: &'a str, user: &'a str) -> [&'a str; 7] {
        ["--", "application", app, "server", server, "user", user]
    }

    /// The most a secret-tool answer may hold; more counts as no answer.
    const MAX_ANSWER: usize = 8192;

    /// Run secret-tool with `input` on stdin. Gives up after a while (an unlock prompt left open).
    /// What it prints comes back in a buffer that is zeroed when dropped (it never reallocates).
    fn run(args: &[&str], input: Option<&str>) -> Option<(bool, Zeroizing<Vec<u8>>)> {
        let mut child = crate::program::unconfined("secret-tool", crate::program::Why::UsersOwnTool).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        {
            let mut stdin = child.stdin.take()?;
            if let Some(i) = input {
                // a borrowed slice of the caller's Secret: no copy of ours; the pipe is the kernel's
                let _ = stdin.write_all(i.as_bytes());
            }
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let mut out = Zeroizing::new(Vec::with_capacity(MAX_ANSWER));
        let mut chunk = Zeroizing::new([0u8; 1024]);
        let mut stdout = child.stdout.take()?;
        loop {
            let n = stdout.read(&mut chunk[..]).unwrap_or(0);
            if n == 0 {
                break;
            }
            if out.len() + n > MAX_ANSWER {
                return None;
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Some((status.success(), out))
    }

    pub fn available() -> bool {
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *AVAILABLE.get_or_init(|| {
            // a search that finds nothing still succeeds, but only with a running Secret Service
            crate::program::unconfined("secret-tool", crate::program::Why::UsersOwnTool)
                .args(["search", "application", "shale-caldav-probe"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        })
    }

    pub fn lookup(app: &str, server: &str, user: &str) -> Option<Secret> {
        let mut args = vec!["lookup"];
        args.extend(attrs(app, server, user));
        match run(&args, None) {
            Some((true, p)) if !p.is_empty() => std::str::from_utf8(&p).ok().map(Secret::new),
            _ => None,
        }
    }

    pub fn store(app: &str, server: &str, user: &str, password: &str) -> bool {
        if !available() {
            return false;
        }
        let label = format!(
            "{}: {user} on {server}",
            if app == super::CALDAV {
                "Shale CalDAV"
            } else if app == super::SOCIAL {
                "Shale social"
            } else if app == super::GIT {
                "Shale git"
            } else if app == "shale-zammad" {
                "Shale Zammad"
            } else if app == "shale-paperless" {
                "Shale Paperless"
            } else if app == super::LOGIN_APP {
                "Shale login"
            } else if app.starts_with("shale-addon/") {
                // (the namespaced layer, `addon.rs`: the built-in sources and the extensions)
                "Shale source"
            } else if app == "shale-matrix" {
                // (the name of `MATRIX`, which only a build with the Matrix feature has)
                "Shale Matrix"
            } else {
                "Shale mail"
            }
        );
        let mut args = vec!["store", "--label", label.as_str()];
        args.extend(attrs(app, server, user));
        // the stored password must read back exactly (no trailing newline is added)
        matches!(run(&args, Some(password)), Some((true, _))) && lookup(app, server, user).is_some_and(|s| s.expose() == password)
    }

    pub fn clear(app: &str, server: &str, user: &str) {
        let mut args = vec!["clear"];
        args.extend(attrs(app, server, user));
        let _ = run(&args, None);
    }
}

/// A mail account with this id has no keyring in tests: saving its password fails.
#[cfg(test)]
pub const NO_KEYRING_ACCOUNT: &str = "no-keyring";

/// Tests: pretend that there is no keyring at all on this thread (`false` undoes it).
#[cfg(test)]
pub fn pretend_no_keyring(on: bool) {
    backend::NONE.with(|n| n.set(on));
}

/// Tests: a pretend keyring in memory (never the real one).
#[cfg(test)]
mod backend {
    use super::NO_KEYRING_ACCOUNT;
    use crate::secret::Secret;
    use std::collections::HashMap;
    use std::sync::Mutex;

    type Key = (String, String, String);
    pub static FAKE: Mutex<Option<HashMap<Key, Secret>>> = Mutex::new(None);

    fn key(app: &str, server: &str, user: &str) -> Key {
        (app.to_string(), server.to_string(), user.to_string())
    }

    thread_local! {
        /// Pretend that this system has no keyring at all (only for the test thread that sets it).
        pub static NONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub fn available() -> bool {
        !NONE.with(|n| n.get())
    }
    pub fn lookup(app: &str, server: &str, user: &str) -> Option<Secret> {
        FAKE.lock().unwrap().as_ref()?.get(&key(app, server, user)).cloned()
    }
    pub fn store(app: &str, server: &str, user: &str, password: &str) -> bool {
        if server.contains(NO_KEYRING_ACCOUNT) || !available() {
            return false;
        }
        FAKE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key(app, server, user), Secret::new(password));
        true
    }
    pub fn clear(app: &str, server: &str, user: &str) {
        if let Some(m) = FAKE.lock().unwrap().as_mut() {
            m.remove(&key(app, server, user));
        }
    }
}

/// macOS: the Keychain (`secrets/keychain.rs`).
#[cfg(all(target_os = "macos", not(test)))]
mod backend {
    pub use super::keychain::{available, clear, lookup, store};
}

/// Windows: the Credential Manager (`secrets/wincred.rs`).
#[cfg(all(windows, not(test)))]
mod backend {
    pub use super::wincred::{available, clear, lookup, store};
}

/// Other systems: no keyring support, passwords stay in the owner-only settings file.
#[cfg(all(not(any(target_os = "linux", target_os = "macos", windows)), not(test)))]
mod backend {
    pub fn available() -> bool {
        false
    }
    pub fn lookup(_: &str, _: &str, _: &str) -> Option<crate::secret::Secret> {
        None
    }
    pub fn store(_: &str, _: &str, _: &str, _: &str) -> bool {
        false
    }
    pub fn clear(_: &str, _: &str, _: &str) {}
}

// The real macOS and Windows stores are compiled in test builds too: the tests of this file use
// the pretend keyring above, `keychain` and `wincred` have tests of their own against the real one.
mod addon;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(any(target_os = "macos", windows, test))]
mod names;
#[cfg(windows)]
mod wincred;

#[cfg(test)]
mod tests {
    // spec: PERF-024
    #[test]
    fn perf_024_a_notice_that_a_thread_leaves_wakes_the_window() {
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = woken.clone();
        crate::jobs::wake_window_with(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        std::thread::spawn(|| super::notice("the keyring refused a secret".into())).join().unwrap();
        // `cargo test` runs the tests as threads of one process, and a notice of another test wakes the same window
        assert!(woken.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    }

    /// The calendar passwords the settings file knows (`for_file` drops the keyring entries of
    /// accounts that are not in the list it gets) and the pretend keyring are shared by the whole
    /// process, so the tests of this module take turns.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }
    use super::*;

    // spec: EXT-094, EXT-049, ZAM-003
    #[test]
    fn ext_094_the_secret_of_an_add_ons_account_is_the_entry_shale_addon_id_account_field() {
        let _serial = serial();
        assert!(set_addon_secret("ext094keys", "acct 1", "token", "tok-1"));
        // in the keyring the app is `shale-addon/<id>`, the server is the account and the user is the field
        assert_eq!(backend::lookup("shale-addon/ext094keys", "acct 1", "token").as_ref().map(|s| s.expose()), Some("tok-1"));
        assert_eq!(addon_secret("ext094keys", "acct 1", "token").as_ref().map(|s| s.expose()), Some("tok-1"));
        let name = addon::Name::new("ext094keys", "acct 1", "token").unwrap();
        assert_eq!(name.keyring_name(), "shale-addon/ext094keys/acct 1/token");
        // another account, another field and another add-on never share the entry
        assert!(addon_secret("ext094keys", "acct 2", "token").is_none() && addon_secret("ext094keys", "acct 1", "code").is_none() && addon_secret("ext094other", "acct 1", "token").is_none());
        // a name that is not valid is no entry
        assert!(!set_addon_secret("Bad Id", "acct 1", "token", "x") && !set_addon_secret("ext094keys", "", "token", "x") && addon_secret("ext094keys", "acct 1", "no/field").is_none());
        clear_addon_secret("ext094keys", "acct 1", "token");
        assert!(addon_secret("ext094keys", "acct 1", "token").is_none() && backend::lookup("shale-addon/ext094keys", "acct 1", "token").is_none());
    }

    // spec: SOC-003
    // spec: SEC-003
    #[test]
    fn social_secrets_have_their_own_keyring_entries() {
        let _serial = serial();
        assert!(social_store("https://social.test", "ada@social.test", "tok-1"));
        assert_eq!(social_lookup("https://social.test", "ada@social.test").as_ref().map(|s| s.expose()), Some("tok-1"));
        assert_eq!(backend::lookup(CALDAV, "https://social.test", "ada@social.test"), None, "not mixed up with calendars");
        assert_eq!(social_store_or_keep("https://social.test", "ada@social.test", &Secret::new("tok-2")), "");
        assert_eq!(social_secret("https://social.test", "ada@social.test", &Secret::new("file")), "tok-2");
        social_clear("https://social.test", "ada@social.test");
        assert_eq!(social_secret("https://social.test", "ada@social.test", &Secret::new("file")), "file");
    }

    // spec: DMS-011
    #[test]
    fn dms_011_the_paperless_token_has_its_own_keyring_entry_and_never_goes_to_a_file() {
        let _serial = serial();
        assert!(paperless_store("https://p.test", "tok-p"));
        assert_eq!(paperless_lookup("https://p.test").as_ref().map(|s| s.expose()), Some("tok-p"));
        assert_eq!(backend::lookup(SOCIAL, "https://p.test", "token"), None, "not mixed up with social accounts");
        assert_eq!(backend::lookup(GIT, "https://p.test", "token"), None, "not mixed up with git tokens");
        assert!(paperless_save("https://p.test", &Secret::new("tok-2")), "the keyring has it");
        assert_eq!(paperless_secret("https://p.test").as_ref().map(|s| s.expose()), Some("tok-2"));
        paperless_clear("https://p.test");
        assert!(paperless_secret("https://p.test").is_none());
        pretend_no_keyring(true);
        assert!(!paperless_save("https://nokr.test", &Secret::new("tok-3")), "no keyring: kept for this run only");
        pretend_no_keyring(false);
        assert_eq!(paperless_secret("https://nokr.test").as_ref().map(|s| s.expose()), Some("tok-3"));
        assert!(notices_now().iter().any(|t| t.contains("Paperless") && t.contains("enter it again")));
        paperless_clear("https://nokr.test");
        assert!(paperless_secret("https://nokr.test").is_none());
    }

    // spec: SYNC-053
    #[test]
    fn git_tokens_have_their_own_keyring_entries_and_without_a_keyring_nothing_is_kept() {
        let _serial = serial();
        assert!(git_token_store("https://git.test", "ada", "tok-g"));
        assert_eq!(git_token("https://git.test", "ada").as_ref().map(|s| s.expose()), Some("tok-g"));
        assert_eq!(backend::lookup(SOCIAL, "https://git.test", "ada"), None, "not mixed up with social accounts");
        assert_eq!(git_token("https://git.test", "bob").map(|s| s.expose().to_string()), None);
        backend::clear(GIT, "https://git.test", "ada");
        assert!(git_token("https://git.test", "ada").is_none());
        pretend_no_keyring(true);
        assert!(!git_token_store("https://git.test", "ada", "tok-g"), "no keyring: not kept");
        assert!(git_token("https://git.test", "ada").is_none());
        pretend_no_keyring(false);
    }

    /// The CalDAV password of an account under its namespaced name (EXT-049).
    fn caldav_entry(server: &str, user: &str) -> Option<Secret> {
        let (name, _) = caldav_name(server, user)?;
        addon::get(&name, None)
    }

    /// A settings entry with a login, as the CalDAV calendars are.
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Dav {
        id: String,
        url: String,
        user: String,
        pw: Secret,
    }

    impl PasswordAccount for Dav {
        fn login(&mut self) -> Option<(&str, &str, &mut Secret)> {
            Some((&self.url, &self.user, &mut self.pw))
        }
    }

    fn dav(id: &str, url: &str, user: &str, pw: &str) -> Dav {
        Dav { id: id.into(), url: url.into(), user: user.into(), pw: pw.into() }
    }

    // spec: SEC-003, MAIL-021, SEC-016
    #[test]
    // its own host: other tests (the calendar dialog) save "ada" at dav.example.com at the same time
    fn passwords_go_to_the_keyring_and_come_back() {
        let _serial = serial();
        let sources = vec![dav("a", "https://sec003.example.com/cal/a/", "ada", "s3cret"), dav("b", "https://SEC003.example.com:443/cal/b/", "ada", "s3cret"), dav("anon", "https://pub.example.com/c/", "", "")];
        let file = for_file(&sources);
        let json = serde_json::to_string(&file).unwrap();
        assert!(!json.contains("s3cret"), "no password in the settings file: {json}");
        assert_eq!(caldav_entry("https://sec003.example.com:443", "ada").as_ref().map(|s| s.expose()), Some("s3cret"), "one entry for the account");
        // reading the settings back
        let mut loaded: Vec<Dav> = serde_json::from_str(&json).unwrap();
        load_passwords(&mut loaded);
        assert_eq!(loaded, sources);
        // the account is removed: its keyring entry goes too
        let _ = for_file(&sources[2..]);
        assert_eq!(caldav_entry("https://sec003.example.com:443", "ada"), None);
    }

    // spec: CAL-032
    #[test]
    fn an_edited_calendar_account_replaces_its_keyring_entry_and_the_old_user_name_entry_goes() {
        let _serial = serial();
        let before = vec![dav("e1", "https://cal032.example.com/cal/a/", "ada-edit", "old-pw"), dav("e2", "https://cal032.example.com/cal/b/", "ada-edit", "old-pw")];
        let _ = for_file(&before);
        let acct = "https://cal032.example.com:443";
        assert_eq!(caldav_entry(acct, "ada-edit").as_ref().map(|s| s.expose()), Some("old-pw"));
        // a new password for the same user: the entry is replaced
        let pw = vec![dav("e1", "https://cal032.example.com/cal/a/", "ada-edit", "new-pw"), dav("e2", "https://cal032.example.com/cal/b/", "ada-edit", "new-pw")];
        let file = for_file(&pw);
        assert!(!serde_json::to_string(&file).unwrap().contains("new-pw"));
        assert_eq!(caldav_entry(acct, "ada-edit").as_ref().map(|s| s.expose()), Some("new-pw"));
        // a new user name: a new entry, the old one is cleared
        let user = vec![dav("e1", "https://cal032.example.com/cal/a/", "ada-edit2", "new-pw"), dav("e2", "https://cal032.example.com/cal/b/", "ada-edit2", "new-pw")];
        let _ = for_file(&user);
        assert_eq!(caldav_entry(acct, "ada-edit2").as_ref().map(|s| s.expose()), Some("new-pw"));
        assert_eq!(caldav_entry(acct, "ada-edit"), None);
        let _ = for_file::<Dav>(&[]);
    }

    // spec: MAIL-021, SEC-016
    #[test]
    fn mail_secrets_have_their_own_entries() {
        let _serial = serial();
        assert!(set_mail_secret("acct-1", MailSecret::Password, "pw-1"));
        assert!(set_mail_secret("acct-1", MailSecret::RefreshToken, "tok-1"));
        assert_eq!(mail_secret("acct-1", MailSecret::Password).as_ref().map(|s| s.expose()), Some("pw-1"));
        assert_eq!(mail_secret("acct-1", MailSecret::RefreshToken).as_ref().map(|s| s.expose()), Some("tok-1"));
        assert_eq!(mail_secret("acct-2", MailSecret::Password), None);
        // a CalDAV entry of the same names is a different entry
        assert_eq!(backend::lookup(CALDAV, "acct-1", "password"), None);
        clear_mail_secret("acct-1", MailSecret::Password);
        assert_eq!(mail_secret("acct-1", MailSecret::Password), None);
        assert_eq!(mail_secret("acct-1", MailSecret::RefreshToken).as_ref().map(|s| s.expose()), Some("tok-1"));
        clear_mail_secret("acct-1", MailSecret::RefreshToken);
    }

    // spec: EXT-049
    #[test]
    fn ext_049_the_secrets_of_the_built_in_sources_are_under_their_namespaced_names_and_the_old_entries_keep_working() {
        let _serial = serial();
        // mail
        assert!(backend::store(MAIL, "acct-049", "refresh-token", "old-mail"));
        assert_eq!(mail_secret("acct-049", MailSecret::RefreshToken).as_ref().map(|s| s.expose()), Some("old-mail"));
        assert_eq!(backend::lookup(MAIL, "acct-049", "refresh-token"), None, "moved on the first read");
        assert_eq!(backend::lookup("shale-addon/shale", "mail:acct-049", "refresh-token").as_ref().map(|s| s.expose()), Some("old-mail"));
        assert!(set_mail_secret("acct-049", MailSecret::RefreshToken, "new-mail"));
        assert_eq!(mail_secret("acct-049", MailSecret::RefreshToken).as_ref().map(|s| s.expose()), Some("new-mail"));
        clear_mail_secret("acct-049", MailSecret::RefreshToken);
        assert_eq!(mail_secret("acct-049", MailSecret::RefreshToken), None);
        // social
        assert!(backend::store(SOCIAL, "https://s049.test", "ada@s049.test", "old-tok"));
        assert_eq!(social_lookup("https://s049.test", "ada@s049.test").as_ref().map(|s| s.expose()), Some("old-tok"));
        assert_eq!(backend::lookup(SOCIAL, "https://s049.test", "ada@s049.test"), None);
        assert_eq!(social_secret("https://s049.test", "ada@s049.test", &Secret::new("file")), "old-tok");
        social_clear("https://s049.test", "ada@s049.test");
        assert_eq!(social_lookup("https://s049.test", "ada@s049.test"), None);
        // CalDAV: an entry of an earlier version is loaded, and a save puts it under the new name
        assert!(backend::store(CALDAV, "https://c049.example.com:443", "ada", "old-dav"));
        let mut loaded = vec![dav("c", "https://c049.example.com/cal/", "ada", "")];
        load_passwords(&mut loaded);
        assert_eq!(loaded[0].pw, "old-dav");
        assert_eq!(backend::lookup(CALDAV, "https://c049.example.com:443", "ada"), None);
        assert_eq!(caldav_entry("https://c049.example.com:443", "ada").as_ref().map(|s| s.expose()), Some("old-dav"));
        let _ = for_file::<Dav>(&[]);
        assert_eq!(caldav_entry("https://c049.example.com:443", "ada"), None, "an account that is gone leaves no entry");
    }

    // spec: EXT-049
    #[cfg(feature = "matrix")]
    #[test]
    fn ext_049_a_matrix_secret_of_an_earlier_version_is_found_under_the_namespaced_name() {
        let _serial = serial();
        assert!(backend::store(MATRIX, "m-049", "tokens", "{\"old\":1}"));
        assert_eq!(matrix_secret("m-049", MatrixSecret::Tokens).as_ref().map(|s| s.expose()), Some("{\"old\":1}"));
        assert_eq!(backend::lookup(MATRIX, "m-049", "tokens"), None);
        clear_matrix_secret("m-049", MatrixSecret::Tokens);
        assert_eq!(matrix_secret("m-049", MatrixSecret::Tokens), None);
    }

    /// Every notice so far, also those an app frame of another test already took.
    fn notices_now() -> Vec<String> {
        SEEN.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    // spec: SEC-011
    #[test]
    fn a_refused_keyring_never_puts_a_new_password_into_the_settings_file() {
        let _serial = serial();
        // the pretend keyring refuses every address that contains NO_KEYRING_ACCOUNT
        let sources = vec![dav("r", "https://no-keyring/cal/", "ada-refused", "typed-this-run")];
        let file = for_file(&sources);
        let json = serde_json::to_string(&file).unwrap();
        assert!(!json.contains("typed-this-run"), "nothing in the file: {json}");
        assert!(sources[0].pw == "typed-this-run", "still in memory for this run");
        let told: Vec<_> = notices_now().into_iter().filter(|t| t.contains("ada-refused")).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("could not be saved") && told[0].contains("again"), "{told:?}");
        // saving again does not repeat the message
        let _ = for_file(&sources);
        assert_eq!(notices_now().iter().filter(|t| t.contains("ada-refused")).count(), 1);
    }

    // spec: SEC-011
    #[test]
    fn a_password_from_the_file_stays_there_while_the_keyring_refuses_and_moves_when_it_takes() {
        let _serial = serial();
        let mut loaded = vec![dav("f", "https://no-keyring/cal/", "ada-old", "old-file-pw")];
        load_passwords(&mut loaded);
        let file = for_file(&loaded);
        assert!(serde_json::to_string(&file).unwrap().contains("old-file-pw"), "the only copy is not dropped");
        assert!(!notices_now().iter().any(|t| t.contains("ada-old")), "nothing was lost, nothing new to say");
        // a keyring that takes it: it leaves the file
        let mut loaded = vec![dav("g", "https://dav.example.com/cal/g/", "ada-old2", "old-file-pw2")];
        load_passwords(&mut loaded);
        let file = for_file(&loaded);
        assert!(!serde_json::to_string(&file).unwrap().contains("old-file-pw2"));
        assert_eq!(caldav_entry("https://dav.example.com:443", "ada-old2").as_ref().map(|s| s.expose()), Some("old-file-pw2"));
    }

    // spec: SEC-011, SEC-021, SEC-003
    #[test]
    fn without_any_keyring_the_password_stays_in_the_owner_only_file_as_documented() {
        let _serial = serial();
        pretend_no_keyring(true);
        let sources = vec![dav("n", "https://nokr.example.com/cal/n/", "ada-nokr", "plain-pw")];
        let file = for_file(&sources);
        let kept = serde_json::to_string(&file).unwrap().contains("plain-pw");
        let social = social_store_or_keep("https://nokr.test", "ada@nokr.test", &Secret::new("tok"));
        pretend_no_keyring(false);
        assert!(kept, "no keyring at all: kept in the file");
        assert!(!notices_now().iter().any(|t| t.contains("ada-nokr") || t.contains("ada@nokr.test")));
        assert_eq!(social, "tok");
    }

    // spec: SEC-011
    #[test]
    fn a_social_secret_the_keyring_refuses_is_kept_for_this_run_and_never_goes_to_the_file() {
        let _serial = serial();
        let kept = social_store_or_keep("https://no-keyring.test", "ada@refuse.test", &Secret::new("app-pw"));
        assert_eq!(kept, "", "not for the settings file");
        assert_eq!(social_secret("https://no-keyring.test", "ada@refuse.test", &Secret::default()), "app-pw", "works for this run");
        assert!(notices_now().iter().any(|t| t.contains("ada@refuse.test") && t.contains("sign in again")));
        // an old secret in the file is moved when the keyring takes it, kept when it refuses
        let mut a = Secret::new("old-token");
        social_move_to_keyring("https://ok.test", "ada@ok.test", &mut a);
        assert_eq!(a, "");
        assert_eq!(social_lookup("https://ok.test", "ada@ok.test").as_ref().map(|s| s.expose()), Some("old-token"));
        let mut b = Secret::new("old-token-2");
        social_move_to_keyring("https://no-keyring.test", "ada@refuse2.test", &mut b);
        assert_eq!(b, "old-token-2");
    }

    // spec: SEC-009
    #[test]
    fn every_password_field_goes_through_password_edit() {
        let _serial = serial();
        let mut bad = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if !name.ends_with(".rs") || name == "secrets.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap();
                if text.contains(".password(true)") {
                    bad.push(name);
                }
            }
        }
        assert!(bad.is_empty(), "use secrets::password_edit for password fields (the key recording must know about them): {bad:?}");
    }

    /// One frame of a window with `add` in it.
    fn frame(ctx: &egui::Context, t: f64, events: Vec<egui::Event>, mut add: impl FnMut(&mut egui::Ui)) {
        let raw = egui::RawInput { time: Some(t), events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| add(ui));
        });
        // no renderer here: drop the font texture upload on purpose (debug builds assert)
        out.textures_delta.clear();
    }

    /// Type "hunter2" into a field made by `add` (it returns the field's response) and say whether
    /// egui's undo history of the field is in use afterwards.
    fn types_into(mut add: impl FnMut(&mut egui::Ui) -> egui::Response) -> bool {
        let ctx = egui::Context::default();
        let mut id = egui::Id::NULL;
        let mut in_flux = false;
        for (t, events) in [(0.0, vec![]), (0.1, vec![egui::Event::Text("hunter2".into())]), (0.2, vec![]), (0.3, vec![])] {
            frame(&ctx, t, events, |ui| {
                let r = add(ui);
                r.request_focus();
                id = r.id;
            });
            in_flux |= egui::text_edit::TextEditState::load(&ctx, id).is_some_and(|s| s.undoer().is_in_flux());
        }
        in_flux
    }

    // spec: SEC-015
    #[test]
    fn a_password_field_keeps_no_undo_history_and_edits_the_locked_buffer() {
        let _serial = serial();
        let mut secret = Secret::default();
        let kept = types_into(|ui| password_edit(ui, &mut secret, "hint", 100.0));
        assert_eq!(secret.expose(), "hunter2", "typed into the locked buffer");
        assert!(!kept, "no undo state is kept for the password");
        assert!(secret_field_shown(), "the key recording is told");
        // the control: a plain password field does record its text for undo
        let mut plain = String::new();
        assert!(types_into(|ui| ui.add(egui::TextEdit::singleline(&mut plain).password(true))), "the check can see an undo history when there is one");
        assert_eq!(plain, "hunter2");
    }

    // spec: SEC-018
    #[test]
    fn the_settings_dialog_says_when_secrets_could_not_be_locked() {
        let _serial = serial();
        crate::secret::fail_locks_on_this_thread(true);
        let _unlocked = Secret::new("x");
        crate::secret::fail_locks_on_this_thread(false);
        let text = where_stored();
        assert!(text.contains(crate::secret::LOCK_LIMIT) && text.contains("encrypted swap"), "{text}");
        // the store of this system is still named (the Keychain and the Credential Manager are not called "keyring")
        assert!(text.contains(store_name()), "{text}");
    }

    // spec: SEC-021
    #[test]
    fn without_a_keyring_the_dialog_names_the_settings_file_and_only_linux_points_to_secret_tool() {
        let _serial = serial();
        pretend_no_keyring(true);
        let text = where_stored();
        pretend_no_keyring(false);
        assert!(text.contains("settings file") && text.contains("readable only by you"), "{text}");
        assert_eq!(text.contains("secret-tool"), cfg!(target_os = "linux"), "{text}");
    }

    // spec: SEC-003
    #[test]
    fn the_dialog_names_the_store_of_this_system() {
        let _serial = serial();
        let text = where_stored();
        let name = if cfg!(target_os = "macos") {
            "macOS Keychain"
        } else if cfg!(windows) {
            "Windows Credential Manager"
        } else {
            "system keyring"
        };
        assert!(text.contains(name), "{text}");
    }
}
