//! The connections the host opens for an account (EXT-018, EXT-042; ADR-0056 decision 3): an extension never gets a
//! password or a token, there is no `secret/get`. It names an account and a server, and the host either sends its HTTP
//! request with the account's credentials added ([`http`]) or opens the connection, signs in and hands over the stream
//! that is logged in (`stream`).
//!
//! * [`Grant`]: the servers (host and ports) an account may reach: its own server and the hosts of the manifest. Checked
//!   before anything is opened, for each address of a redirect too.
//! * [`Credentials`]: what the host adds: Basic (user name and password) or Bearer (a token, asked for again at each
//!   request so that an OAuth token is renewed). The host makes them from the keyring; they are never given to the
//!   caller of [`http::request`], and never in what it gets back or in an error.
//!
//! The built-in sources use this too (the social accounts' API requests, `social::api_with`, the Zammad client, the
//! CalDAV client, EXT-084), and so does the mail code for its own connections (the sync and the sender, EXT-085), so it
//! is code that runs, not an API for tests. A stream goes to another process as `net/data` messages of the protocol,
//! copied by [`relay`] (EXT-061), which the extension host's connection service uses (`extension::net`, EXT-062).

pub(crate) mod budget;
pub mod http;
pub(crate) mod idle_watch;
pub(crate) mod relay;
pub(crate) mod stream;
pub(crate) mod stream_log;
#[cfg(test)]
pub(crate) mod stream_tests;
#[cfg(test)]
mod tests;
pub mod write_pass;

use std::sync::Arc;
use zeroize::Zeroizing;

pub use crate::grant::Grant;

/// How long a connection to one address may take to be made (SEC-078, ADR-0065 section 5.5): 10 s. The mail client's
/// `Limits` start from it, so every stream the host opens, for an extension or for its own mail, has it.
pub use crate::netlimits::CONNECT_TIMEOUT;

/// What the host adds to a request of an account. Never shown: `Debug` says only the kind.
#[derive(Clone)]
pub enum Credentials {
    /// None: a server that needs no login.
    None,
    /// `Authorization: Basic` from a user name and a password (the CalDAV client sends through here with it, EXT-084).
    Basic { user: String, password: crate::secret::Secret },
    /// `Authorization: Bearer <token>`; the token is asked for at each request (an OAuth token that ran out is renewed).
    Bearer(Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>),
    /// `Authorization: Token token=<token>` (Zammad's user token, EXT-060); asked for at each request, like Bearer.
    Token(Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>),
    /// `Cookie: <cookies>` (the pasted session of a sink, EXT-135); asked for at each request, already cleaned to `name=value` pairs.
    Cookie(Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>),
    /// `x-api-key: <value>` (EXT-443).
    ApiKey(Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>),
    /// `Authorization: Token <value>`, or `Bearer <value>` when the value begins with `bearer_prefix` (EXT-443).
    AuthToken { secret: Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>, bearer_prefix: Option<String> },
}

impl Credentials {
    /// A Bearer token that does not change.
    pub fn bearer(token: &str) -> Credentials {
        let token = Zeroizing::new(token.to_string());
        Credentials::Bearer(Arc::new(move || Ok(token.clone())))
    }

    /// A `Token token=` token that does not change. Built for tests only: an add-on's account asks the keyring at each request
    /// (`extension/accounts/credential.rs`), and the built-in Zammad that used this is gone (EXT-106).
    #[cfg(test)]
    pub fn token(token: &str) -> Credentials {
        let token = Zeroizing::new(token.to_string());
        Credentials::Token(Arc::new(move || Ok(token.clone())))
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Credentials::None => "Credentials::None",
            Credentials::Basic { .. } => "Credentials::Basic(..)",
            Credentials::Bearer(_) => "Credentials::Bearer(..)",
            Credentials::Token(_) => "Credentials::Token(..)",
            Credentials::Cookie(_) => "Credentials::Cookie(..)",
            Credentials::ApiKey(_) => "Credentials::ApiKey(..)",
            Credentials::AuthToken { .. } => "Credentials::AuthToken(..)",
        })
    }
}

/// One account as the host knows it: the servers it may reach and the credentials the host adds. An extension names the
/// account by its id and is never given any of this.
#[derive(Clone, Debug)]
pub struct ConnectAccount {
    pub grant: Grant,
    pub credentials: Credentials,
}
