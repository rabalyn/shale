//! Signing in with the browser (CHAT-210 to CHAT-223).
//!
//! Two ways, the same shape: the browser opens the server's page, the person signs in there (Shale never sees a
//! password), and the browser ends at an address on this computer (`http://127.0.0.1:<port>/`, the only `http` that
//! is used, and only for that answer) where [`oauth_loopback::Loopback`](crate::oauth_loopback::Loopback) waits for it.
//!
//! - **OAuth 2.0** through the account service of the server (Matrix Authentication Service) when the server
//!   has one: the SDK finds it, Shale registers itself there once (the client ID is kept per account service),
//!   the SDK builds the authorization address with PKCE and a state and completes the login with the code.
//! - **The older single sign-on** of the homeserver itself (`m.login.sso`, then `m.login.token`) when it has no
//!   account service. A [`Command::SignIn`](super::Command::SignIn) can also ask for it by name.
//!
//! The authorization address is opened only through `opener::open_signin_url` (`https` only; a test that sets
//! `Config::allow_local_http` also lets `http` to this computer through, and its installed test browser gets it).
//! What was made for an account (its store folder, its keyring entries) is
//! removed again when the sign-in does not end well.

use super::accounts::{self, Method, Record};
use super::hub::{build_client_with, words, Hub, Source};
use super::target::{self, Target};
use super::{AccountInfo, Event, SignInStep};
use crate::oauth_loopback::{self, Callback, Loopback};
use matrix_sdk::authentication::oauth::registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType};
use matrix_sdk::authentication::oauth::ClientId;
use matrix_sdk::reqwest::Url;
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::UserId;
use matrix_sdk::utils::UrlOrQuery;
use matrix_sdk::Client;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The name a server's account page shows for Shale, and the device's name.
const CLIENT_NAME: &str = "Shale";
/// The home page of the client (the account service shows it).
const CLIENT_URI: &str = "https://github.com/rabalyn/shale";

/// A sign-in that is waiting for the browser holds the slot of the hub until it ends.
struct Slot<'a>(&'a Hub);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.end_signin();
    }
}

impl Hub {
    /// The whole sign-in: ends with [`Event::SignedIn`] or [`Event::Failed`].
    pub(super) async fn sign_in(&self, input: &str, legacy: bool) {
        match self.sign_in_inner(input, legacy).await {
            Ok(record) => self.out.send(Event::SignedIn { account: AccountInfo::of(&record), restored: false }),
            Err(message) => self.out.failed("sign in", message),
        }
    }

    async fn sign_in_inner(&self, input: &str, legacy: bool) -> Result<Record, String> {
        let target = target::parse(input, self.allow_local_http)?;
        if !crate::secrets::keyring_available() {
            return Err(accounts::NO_KEYRING.to_string());
        }
        let cancel = self.begin_signin()?;
        let _slot = Slot(self);
        let id = accounts::new_account_id()?;
        let key = accounts::new_store_key()?;
        accounts::save_store_key(&id, &key)?;
        let outcome = self.sign_in_account(&id, &key, &target, legacy, cancel).await;
        if outcome.is_err() {
            // nothing of the account stays: not its store, not its secrets
            accounts::clear_secrets(&id);
            // a store that cannot be removed now is noted and removed at the next start, which the failure of this sign-in need not say again
            let _ = self.remove_store(&id).await;
        }
        outcome
    }

    async fn sign_in_account(&self, id: &str, key: &str, target: &Target, legacy: bool, cancel: Arc<AtomicBool>) -> Result<Record, String> {
        self.out.send(Event::SignInProgress { step: SignInStep::Discovering });
        let (client, hosts) = build_client_with(Source::Discover(&target.server), &[], Some(&super::redirects::account_key(id)), &self.layout.store_dir(id), key, self.send_policy().exclude_insecure).await?;
        let oauth_server = if legacy {
            None
        } else {
            match client.oauth().server_metadata().await {
                Ok(metadata) => Some(metadata),
                Err(e) if e.is_not_supported() => None,
                Err(e) => return Err(format!("The account service of the server could not be read: {}", words(e))),
            }
        };
        let (method, client_id) = match oauth_server {
            Some(metadata) => (Method::OAuth, Some(self.sign_in_oauth(&client, target, metadata.issuer.as_str(), cancel).await?)),
            None => {
                self.sign_in_sso(&client, cancel).await?;
                (Method::Sso, None)
            }
        };
        let (Some(meta), Some(tokens)) = (client.session_meta(), client.session_tokens()) else {
            return Err("The server said yes, but sent no session.".to_string());
        };
        let record = Record { id: id.to_string(), user_id: meta.user_id.to_string(), device_id: meta.device_id.to_string(), homeserver: client.homeserver().to_string(), method, client_id, hosts };
        if let Err(message) = accounts::save_tokens(id, &tokens).and_then(|()| self.layout.save(&record)) {
            // a session that cannot be kept would be a device on the server nobody can sign out: end it
            let _ = client.logout().await;
            return Err(message);
        }
        // what the person allowed for the typed server at this sign-in (its `.well-known` named another server) stays with the account
        super::redirects::carry_over(&super::redirects::login_key(&target.server), &super::redirects::account_key(id));
        self.adopt(id, client);
        Ok(record)
    }

    /// The browser part of OAuth: the client ID, the address, the answer, the code for tokens. Returns the client ID.
    async fn sign_in_oauth(&self, client: &Client, target: &Target, issuer: &str, cancel: Arc<AtomicBool>) -> Result<String, String> {
        let oauth = client.oauth();
        let cached = self.layout.client_id(issuer);
        let reused = cached.is_some();
        let client_id = match cached {
            Some(client_id) => {
                oauth.restore_registered_client(ClientId::new(client_id.clone()));
                client_id
            }
            None => {
                let response = oauth.register_client(&client_metadata()?).await.map_err(|e| format!("The account service did not accept Shale as a client: {}", words(e)))?;
                let client_id = response.client_id.as_str().to_string();
                self.layout.set_client_id(issuer, &client_id)?;
                client_id
            }
        };
        self.out.send(Event::SignInProgress { step: SignInStep::ClientRegistered { reused } });
        let outcome = self.oauth_browser(client, target, cancel).await;
        if outcome.is_err() && reused {
            // the service may have lost the registration (a reset server): the next sign-in registers Shale again
            self.layout.forget_client_id(issuer);
        }
        outcome.map(|()| client_id)
    }

    async fn oauth_browser(&self, client: &Client, target: &Target, cancel: Arc<AtomicBool>) -> Result<(), String> {
        let oauth = client.oauth();
        let loopback = Loopback::bind().map_err(|e| e.to_string())?;
        let redirect = Url::parse(&format!("http://127.0.0.1:{}/", loopback.port)).map_err(words)?;
        let mut login = oauth.login(redirect, None, None, None);
        if let Some(user) = target.user_id.as_deref().and_then(|u| UserId::parse(u).ok()) {
            login = login.user_id_hint(&user);
        }
        let data = login.build().await.map_err(|e| format!("The sign-in address could not be made: {}", words(e)))?;
        let (state, port) = (data.state.secret().clone(), loopback.port);
        open_browser(data.url.as_str(), self.allow_local_http)?;
        self.out.send(Event::SignInProgress { step: SignInStep::WaitingForBrowser { url: data.url.to_string() } });
        let query = wait_for_browser(loopback, cancel, self.signin_timeout, move |head| judge(head, port, &state, "code")).await;
        let query = match query {
            Ok(query) => query,
            Err(message) => {
                oauth.abort_login(&data.state).await;
                return Err(message);
            }
        };
        self.out.send(Event::SignInProgress { step: SignInStep::Finishing });
        oauth.finish_login(UrlOrQuery::Query(query)).await.map_err(|e| format!("The server did not finish the sign-in: {}", words(e)))
    }

    /// The older sign-in: the homeserver's own single sign-on page, and a login token in the answer.
    async fn sign_in_sso(&self, client: &Client, cancel: Arc<AtomicBool>) -> Result<(), String> {
        let auth = client.matrix_auth();
        let types = auth.get_login_types().await.map_err(|e| format!("The server did not say how to sign in: {}", words(e)))?;
        if !types.flows.iter().any(|flow| matches!(flow, LoginType::Sso(_))) {
            return Err("This server offers no sign-in with a browser, and Shale does not ask for passwords.".to_string());
        }
        let loopback = Loopback::bind().map_err(|e| e.to_string())?;
        let (state, port) = (accounts::new_store_key()?[..32].to_string(), loopback.port);
        let url = auth.get_sso_login_url(&format!("http://127.0.0.1:{port}/?state={state}"), None).await.map_err(|e| format!("The sign-in address could not be made: {}", words(e)))?;
        open_browser(&url, self.allow_local_http)?;
        self.out.send(Event::SignInProgress { step: SignInStep::WaitingForBrowser { url } });
        let query = wait_for_browser(loopback, cancel, self.signin_timeout, move |head| judge(head, port, &state, "loginToken")).await?;
        self.out.send(Event::SignInProgress { step: SignInStep::Finishing });
        let login = auth.login_with_sso_callback(UrlOrQuery::Query(query)).map_err(|e| format!("The answer of the browser was not a sign-in: {}", words(e)))?;
        login.initial_device_display_name(CLIENT_NAME).await.map_err(|e| format!("The server did not finish the sign-in: {}", words(e)))?;
        Ok(())
    }
}

/// What Shale tells the account service about itself when it registers (dynamic client registration, RFC 7591): a
/// native app that signs in with the authorization code and a redirect to this computer.
fn client_metadata() -> Result<Raw<ClientMetadata>, String> {
    let redirect = Url::parse("http://127.0.0.1/").map_err(words)?;
    let home = Url::parse(CLIENT_URI).map_err(words)?;
    let mut metadata = ClientMetadata::new(ApplicationType::Native, vec![OAuthGrantType::AuthorizationCode { redirect_uris: vec![redirect] }], Localized::new(home, []));
    metadata.client_name = Some(Localized::new(CLIENT_NAME.to_string(), []));
    Raw::new(&metadata).map_err(words)
}

/// Open the sign-in address in the browser (only `https`, CHAT-201).
///
/// `allow_local_http` is only set by a test, for the pretend servers on this computer.
fn open_browser(url: &str, allow_local_http: bool) -> Result<(), String> {
    crate::opener::open_signin_url(url, allow_local_http).map_err(|e| format!("The browser could not be opened: {e}"))
}

/// Judge one request that reached the listener: the right path and host (the loopback rules of the mail sign-in),
/// the `state` that was sent, and either the key `wanted` (`code`, `loginToken`) or the server's `error`. The query
/// as sent goes to the SDK.
fn judge(head: &str, port: u16, state: &str, wanted: &str) -> Callback {
    let (query, params) = match oauth_loopback::parse_request(head, port) {
        Ok(request) => request,
        Err(rejected) => return rejected,
    };
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if !get("state").is_some_and(|s| oauth_loopback::same_bytes(s, state)) {
        return Callback::Reject(400, "the state does not match");
    }
    if let Some(error) = get("error") {
        return Callback::Denied(match error {
            "access_denied" => "The sign-in was cancelled in the browser.".to_string(),
            other => format!("The server refused the sign-in: {}{}", oauth_loopback::clean(other), get("error_description").map(|d| format!(" ({})", oauth_loopback::clean(d))).unwrap_or_default()),
        });
    }
    if get(wanted).is_some_and(|v| !v.is_empty()) {
        Callback::Code(query)
    } else {
        Callback::Reject(400, "no sign-in in the answer")
    }
}

/// Wait for the browser's answer on a thread of its own (the listener blocks; the Matrix thread must not).
async fn wait_for_browser(loopback: Loopback, cancel: Arc<AtomicBool>, timeout: std::time::Duration, judge: impl Fn(&str) -> Callback + Send + 'static) -> Result<String, String> {
    tokio::task::spawn_blocking(move || loopback.wait(&cancel, timeout, &judge)).await.map_err(|_| "The wait for the browser ended unexpectedly.".to_string())?.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(target: &str, port: u16) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n")
    }

    // spec: CHAT-211
    #[test]
    fn chat_211_the_answer_of_the_browser_needs_the_state_the_host_and_the_key() {
        let ok = judge(&head("/?state=S1&code=C1", 4000), 4000, "S1", "code");
        assert_eq!(ok, Callback::Code("state=S1&code=C1".to_string()), "the query goes on as sent");
        assert_eq!(judge(&head("/?state=S1&loginToken=T1", 4000), 4000, "S1", "loginToken"), Callback::Code("state=S1&loginToken=T1".to_string()));
        assert!(matches!(judge(&head("/?state=OTHER&code=C1", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "a wrong state");
        assert!(matches!(judge(&head("/?code=C1", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "no state");
        assert!(matches!(judge(&head("/?state=S1", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "no code");
        assert!(matches!(judge(&head("/?state=S1&code=", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "an empty code");
        assert!(matches!(judge(&head("/?state=S1&loginToken=T", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "the other flow's key");
        assert!(matches!(judge(&head("/other?state=S1&code=C", 4000), 4000, "S1", "code"), Callback::Reject(404, _)), "a wrong path");
        assert!(matches!(judge(&head("/?state=S1&code=C", 4001), 4000, "S1", "code"), Callback::Reject(400, _)), "a wrong host");
        assert!(matches!(judge("POST / HTTP/1.1\r\nHost: 127.0.0.1:4000\r\n", 4000, "S1", "code"), Callback::Reject(405, _)));
    }

    // spec: CHAT-211
    #[test]
    fn chat_211_a_no_in_the_browser_is_a_denial_with_words() {
        match judge(&head("/?state=S1&error=access_denied", 4000), 4000, "S1", "code") {
            Callback::Denied(text) => assert!(text.contains("cancelled")),
            other => panic!("{other:?}"),
        }
        match judge(&head("/?state=S1&error=server_error&error_description=It%20broke", 4000), 4000, "S1", "code") {
            Callback::Denied(text) => assert!(text.contains("server_error") && text.contains("It broke"), "{text}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(judge(&head("/?error=access_denied", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "an error without the state is not ours");
    }

    // spec: CHAT-212
    #[test]
    fn chat_212_shale_registers_as_a_native_client_with_a_loopback_redirect() {
        let json = client_metadata().unwrap();
        let value: serde_json::Value = serde_json::from_str(json.json().get()).unwrap();
        assert_eq!(value["client_name"], "Shale");
        assert_eq!(value["client_uri"], CLIENT_URI);
        assert_eq!(value["application_type"], "native");
        assert_eq!(value["redirect_uris"], serde_json::json!(["http://127.0.0.1/"]));
        assert_eq!(value["token_endpoint_auth_method"], "none", "a public client: no secret");
    }
}
