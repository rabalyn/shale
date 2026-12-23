//! Signing in with the browser (CHAT-210 to CHAT-223, EXT-168).
//!
//! Two ways, the same shape: the browser opens the server's page, the person signs in there (Shale never sees a
//! password), and the browser ends at an address on this computer (`http://127.0.0.1:<port>/`, the only `http` that
//! is used, and only for that answer). The browser and the listener are the program's, not the crate's: [`Browser`] reserves the
//! address before the SDK makes the sign-in address, and opens it and hands back the `code` (or the `loginToken`) once, to this add-on only.
//!
//! - **OAuth 2.0** through the account service of the server (Matrix Authentication Service) when the server
//!   has one: the SDK finds it, Shale registers itself there once (the client ID is kept per account service),
//!   the SDK builds the authorization address with PKCE and a state and completes the login with the code.
//! - **The older single sign-on** of the homeserver itself (`m.login.sso`, then `m.login.token`) when it has no
//!   account service. A [`Command::SignIn`](super::Command::SignIn) can also ask for it by name.
//!
//! The `state` of the answer is the program's: the address goes out with the text `{state}` where the SDK's own state was, the program puts its
//! own there and checks it, and the crate finishes the login with the SDK's state and the answer's `code`.
//! What was made for an account (its store folder, its session) is removed again when the sign-in does not end well.

use super::accounts::{self, Method, Record};
use super::hub::{build_client_with, words, Hub, Source};
use super::target::{self, Target};
use super::{AccountInfo, Event, SignInStep};
use matrix_sdk::authentication::oauth::registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType};
use matrix_sdk::authentication::oauth::ClientId;
use matrix_sdk::reqwest::Url;
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::UserId;
use matrix_sdk::utils::UrlOrQuery;
use matrix_sdk::Client;
use shale_source_protocol::{AccountCommand, RedirectGive};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The name a server's account page shows for Shale, and the device's name.
const CLIENT_NAME: &str = "Shale";
/// The home page of the client (the account service shows it).
const CLIENT_URI: &str = "https://github.com/rabalyn/shale";
/// What stands for the state of the browser's answer in an address that goes to the program (EXT-168).
const STATE_PLACEHOLDER: &str = "{state}";

/// A sign-in that is waiting for the browser holds the slot of the hub until it ends.
struct Slot<'a>(&'a Hub);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.end_signin();
    }
}

impl Hub {
    /// The whole sign-in: ends with [`Event::SignedIn`] or [`Event::Failed`]. `account` is the id the host gave the account (none: a new one is made).
    pub(super) async fn sign_in(&self, account: Option<&str>, input: &str, legacy: bool) {
        match self.sign_in_inner(account, input, legacy).await {
            Ok(record) => self.out.send(Event::SignedIn { account: AccountInfo::of(&record), restored: false }),
            Err(message) => self.out.failed(AccountCommand::SignIn, account, message),
        }
    }

    async fn sign_in_inner(&self, account: Option<&str>, input: &str, legacy: bool) -> Result<Record, String> {
        let target = target::parse(input, self.allow_local_http)?;
        if !self.services.sessions.available() {
            return Err(NO_KEYRING.to_string());
        }
        let cancel = self.begin_signin()?;
        let _slot = Slot(self);
        let id = match account {
            Some(host_id) => accounts::local_id(host_id),
            None => accounts::new_account_id()?,
        };
        let key = accounts::new_store_key()?;
        let outcome = self.sign_in_account(&id, &key, &target, legacy, cancel).await;
        if outcome.is_err() {
            // nothing of the account stays: not its store, not its session
            self.services.sessions.clear(&id);
            // a store that cannot be removed now is noted and removed at the next start, which the failure of this sign-in need not say again
            let _ = self.remove_store(&id).await;
        }
        outcome
    }

    async fn sign_in_account(&self, id: &str, key: &str, target: &Target, legacy: bool, cancel: Arc<AtomicBool>) -> Result<Record, String> {
        self.out.send(Event::SignInProgress { step: SignInStep::Discovering });
        let (client, hosts) = build_client_with(&self.services.net.with_account(id), Source::Discover(&target.server), &[], &self.layout.store_dir(id), key, self.send_policy().exclude_insecure, true).await?;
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
        let session = crate::sessions::Session { tokens, store_key: key.to_string() };
        // the host keeps the session before the account is recorded and the sign-in is done: one it cannot keep is no sign-in (CHAT-230)
        let kept = match self.services.sessions.save(id, Some(&record.device_id), &session).await {
            Ok(()) => self.layout.save(&record),
            Err(why) => Err(format!("The sign-in could not be kept: {why}")),
        };
        if let Err(message) = kept {
            // a session that cannot be kept would be a device on the server nobody can sign out: end it
            let _ = client.logout().await;
            return Err(message);
        }
        self.adopt(id, client, key.to_string());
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
        let redirect = Url::parse(&self.services.browser.redirect_uri()?).map_err(words)?;
        let mut login = oauth.login(redirect, None, None, None);
        if let Some(user) = target.user_id.as_deref().and_then(|u| UserId::parse(u).ok()) {
            login = login.user_id_hint(&user);
        }
        let data = login.build().await.map_err(|e| format!("The sign-in address could not be made: {}", words(e)))?;
        let sdk_state = data.state.secret().clone();
        let url = with_state_placeholder(data.url.as_str(), &sdk_state)?;
        self.out.send(Event::SignInProgress { step: SignInStep::WaitingForBrowser { url: data.url.to_string() } });
        let answer = match self.services.browser.open_and_give(url, RedirectGive::Code, cancel, self.signin_timeout).await {
            Ok(answer) => answer,
            Err(message) => {
                oauth.abort_login(&data.state).await;
                return Err(message);
            }
        };
        let Some(code) = answer.code.as_ref() else {
            oauth.abort_login(&data.state).await;
            return Err("The answer of the browser had no sign-in in it.".to_string());
        };
        self.out.send(Event::SignInProgress { step: SignInStep::Finishing });
        let query = query_of(&[("code", code.expose()), ("state", &sdk_state)])?;
        oauth.finish_login(UrlOrQuery::Query(query)).await.map_err(|e| format!("The server did not finish the sign-in: {}", words(e)))
    }

    /// The older sign-in: the homeserver's own single sign-on page, and a login token in the answer.
    async fn sign_in_sso(&self, client: &Client, cancel: Arc<AtomicBool>) -> Result<(), String> {
        let auth = client.matrix_auth();
        let types = auth.get_login_types().await.map_err(|e| format!("The server did not say how to sign in: {}", words(e)))?;
        if !types.flows.iter().any(|flow| matches!(flow, LoginType::Sso(_))) {
            return Err("This server offers no sign-in with a browser, and Shale does not ask for passwords.".to_string());
        }
        let reserved = self.services.browser.redirect_uri()?;
        let own_state = accounts::new_store_key()?[..32].to_string();
        let url = auth.get_sso_login_url(&format!("{reserved}?state={own_state}"), None).await.map_err(|e| format!("The sign-in address could not be made: {}", words(e)))?;
        // the state sits percent-encoded in the address, inside the redirect address (`?state=` is `%3Fstate%3D`)
        let encoded = format!("%3Fstate%3D{own_state}");
        if !url.contains(&encoded) {
            return Err("The sign-in address of the server could not be read.".to_string());
        }
        let to_browser = url.replacen(&encoded, &format!("%3Fstate%3D{STATE_PLACEHOLDER}"), 1);
        self.out.send(Event::SignInProgress { step: SignInStep::WaitingForBrowser { url } });
        let answer = self.services.browser.open_and_give(to_browser, RedirectGive::LoginToken, cancel, self.signin_timeout).await?;
        let Some(token) = answer.login_token.as_ref() else { return Err("The answer of the browser had no sign-in in it.".to_string()) };
        self.out.send(Event::SignInProgress { step: SignInStep::Finishing });
        let login = auth.login_with_sso_callback(UrlOrQuery::Query(query_of(&[("loginToken", token.expose())])?)).map_err(|e| format!("The answer of the browser was not a sign-in: {}", words(e)))?;
        login.initial_device_display_name(CLIENT_NAME).await.map_err(|e| format!("The server did not finish the sign-in: {}", words(e)))?;
        Ok(())
    }
}

/// Why nothing is signed in when no session can be kept (CHAT-230): the tokens and the key of the store are never kept in a file.
pub(super) const NO_KEYRING: &str = "Shale keeps the Matrix sign-in in the system keyring, and the keyring cannot be used (none is running, or it refused). Nothing was saved.";

/// `url` with the value of its `state` parameter, which is `state` as the SDK made it, replaced by [`STATE_PLACEHOLDER`]: the program puts its own
/// there. Fails when the address has no such parameter (the SDK changed what it makes).
fn with_state_placeholder(url: &str, state: &str) -> Result<String, String> {
    let wanted = format!("state={state}");
    let found = [format!("?{wanted}"), format!("&{wanted}")].into_iter().find(|w| url.contains(w.as_str()));
    match found {
        Some(w) => Ok(url.replacen(&w, &format!("{}state={STATE_PLACEHOLDER}", &w[..1]), 1)),
        None => Err("The sign-in address of the server could not be read.".to_string()),
    }
}

/// A query string of these pairs, percent-encoded.
fn query_of(pairs: &[(&str, &str)]) -> Result<String, String> {
    let mut url = Url::parse("http://localhost/").map_err(words)?;
    {
        let mut q = url.query_pairs_mut();
        for (k, v) in pairs {
            q.append_pair(k, v);
        }
    }
    url.query().map(str::to_string).ok_or_else(|| "The answer of the browser could not be read.".to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-168
    #[test]
    fn ext_168_the_state_of_the_sdk_in_the_address_is_replaced_by_the_placeholder_and_the_answer_is_built_with_the_sdks_state() {
        let url = "https://auth.example.org/authorize?response_type=code&client_id=C&redirect_uri=http%3A%2F%2F127.0.0.1%3A4000%2F&state=AbC-123_x&code_challenge=Z";
        assert_eq!(with_state_placeholder(url, "AbC-123_x").unwrap(), "https://auth.example.org/authorize?response_type=code&client_id=C&redirect_uri=http%3A%2F%2F127.0.0.1%3A4000%2F&state={state}&code_challenge=Z");
        assert_eq!(with_state_placeholder("https://a.example/x?state=S1&b=2", "S1").unwrap(), "https://a.example/x?state={state}&b=2", "first parameter");
        assert!(with_state_placeholder(url, "other").is_err(), "an address without that state is not one the SDK made");
        assert_eq!(query_of(&[("code", "a b&c=d"), ("state", "S")]).unwrap(), "code=a+b%26c%3Dd&state=S", "the code is encoded, never glued");
        assert_eq!(query_of(&[("loginToken", "T")]).unwrap(), "loginToken=T");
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
