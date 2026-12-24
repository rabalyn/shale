//! What an add-on that holds its own session needs of the host (#1021, ADR-0072 decisions 1 and 2, EXT-168, EXT-171, EXT-172): the OAuth code of a
//! redirect handed back once, the session secret handed to its own add-on only, and a host asking to be put on the account's list at run time. The
//! features are `session-secret` and `net-allow`. [`ChatSupport`] says which of the chat features two sides agreed on.
//!
//! None of these values is ever printed: [`ChatSecret`] shows only a length in `Debug`, so a secret cannot get into a log or a panic message by way of
//! the message structs.

use super::flow::FlowAnswer;
use super::hello::{feature, Negotiated, ProtocolVersion};
use crate::validate::{check_id, check_text, fail, Validate, ValidationError, MAX_ID, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

/// Host to add-on: an account is opened with its session, if there is one ([`AccountOpen`], answered with [`ChatAck`](super::ChatAck)).
pub const ACCOUNT_OPEN: &str = "account/open";
/// Host to add-on: the account is closed; the add-on stops its client and drops what it holds in memory ([`AccountClose`]).
pub const ACCOUNT_CLOSE: &str = "account/close";
/// Add-on to host: a new or changed session to keep in the keyring ([`AccountSession`], answered with [`ChatAck`](super::ChatAck)).
pub const ACCOUNT_SESSION: &str = "account/session";
/// Add-on to host: a host that appeared while the account is open asks to be put on its list ([`NetAllow`], EXT-172).
pub const NET_ALLOW: &str = "net/allow";
/// The error code of a `net/allow` the host refused; the message says why in words.
pub const NET_ALLOW_REFUSED: i64 = -32010;

/// A secret on the wire: a token, a store key, a recovery key or an OAuth code. It is plain text in the JSON, and `Debug` prints only how long it is.
/// The host never logs it, never writes it to a note and never sends it to another add-on (EXT-171).
/// The text is kept in a `zeroize::Zeroizing<String>`, so it is wiped from memory when the value is dropped (EXT-253). On the wire it is still the plain string: it
/// serializes as a JSON string and reads from one, as it did before (no `serde` feature of `zeroize` is needed for that).
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub struct ChatSecret(Zeroizing<String>);

impl From<String> for ChatSecret {
    fn from(text: String) -> ChatSecret {
        ChatSecret(Zeroizing::new(text))
    }
}

impl Serialize for ChatSecret {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl ChatSecret {
    pub fn new(text: &str) -> ChatSecret {
        ChatSecret(Zeroizing::new(text.to_string()))
    }

    /// The text, for the one place that uses it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ChatSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChatSecret({} bytes)", self.0.len())
    }
}

fn check_secret(field: &str, s: &ChatSecret) -> Result<(), ValidationError> {
    if s.0.is_empty() || s.0.chars().any(char::is_control) {
        return Err(fail(field, "is empty or has a control character"));
    }
    check_text(field, &s.0, MAX_TEXT)
}

/// Which chat features two sides agreed on (EXT-162): a feature counts only when both list it **and** the negotiated version is 1.2 or higher, so a 1.1 peer
/// that lists a name by mistake still gets none of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChatSupport {
    pub timeline: bool,
    pub send: bool,
    pub trust: bool,
    pub media: bool,
    pub session_secret: bool,
    pub net_allow: bool,
    /// `chat-stored` (EXT-414, #1545): the add-on keeps the IDs of sent messages and answers `chat/stored`. It is a feature of its own, not one of `V1_2`.
    pub stored: bool,
    /// `chat-held` (EXT-500, #1548): the add-on asks before it sends what waited more than a day. A feature of its own.
    pub held: bool,
}

impl ChatSupport {
    pub fn of(negotiated: &Negotiated) -> ChatSupport {
        let ok = negotiated.version >= ProtocolVersion::V1_2;
        let has = |name: &str| ok && negotiated.has(name);
        ChatSupport {
            timeline: has(feature::CHAT_TIMELINE),
            send: has(feature::CHAT_SEND),
            trust: has(feature::CHAT_TRUST),
            media: has(feature::CHAT_MEDIA),
            session_secret: has(feature::SESSION_SECRET),
            net_allow: has(feature::NET_ALLOW),
            stored: has(feature::CHAT_STORED),
            held: has(feature::CHAT_HELD),
        }
    }

    /// At least one chat feature is in use.
    pub fn any(&self) -> bool {
        *self != ChatSupport::default()
    }
}

open_enum! {
    /// What the redirect of a sign-in hands to the add-on (EXT-168): the OAuth 2.0 `code`, or the single sign-on `loginToken`.
    RedirectGive {
        Code = "code",
        LoginToken = "login_token",
    }
}

/// The values of the [`FlowAnswer`] to a step `OpenUrlAndGive` (EXT-168): what the redirect carried, handed to **this add-on only, once**. The host keeps
/// it nowhere after the answer. A password field is still `{"stored": true}` (EXT-094); this is the one other secret that reaches an add-on, because
/// matrix-sdk does the token exchange itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectAnswer {
    /// The OAuth `code`, with the `state` the redirect came back with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<ChatSecret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The single sign-on `loginToken`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_token: Option<ChatSecret>,
    /// The address the host's listener gave the identity provider, which the token exchange repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
}

impl RedirectAnswer {
    /// The answer the host sends: the values, and `confirmed` since the person went through the browser.
    pub fn to_answer(&self) -> FlowAnswer {
        FlowAnswer { values: serde_json::to_value(self).ok(), confirmed: true }
    }

    /// What an add-on reads from the answer to its step `give`: the value it asked for must be there, and a `{"stored": true}` marker or any other
    /// shape is refused.
    pub fn from_answer(answer: &FlowAnswer, give: &RedirectGive) -> Result<RedirectAnswer, ValidationError> {
        let values = answer.values.clone().unwrap_or(Value::Null);
        let parsed: RedirectAnswer = serde_json::from_value(values).map_err(|e| fail("redirect.values", e.to_string()))?;
        parsed.check(give)?;
        Ok(parsed)
    }

    /// The value `give` names is there, and every text is within its limits.
    pub fn check(&self, give: &RedirectGive) -> Result<(), ValidationError> {
        match give {
            RedirectGive::Code => check_secret("redirect.code", self.code.as_ref().ok_or_else(|| fail("redirect.code", "is missing"))?)?,
            RedirectGive::LoginToken => check_secret("redirect.login_token", self.login_token.as_ref().ok_or_else(|| fail("redirect.login_token", "is missing"))?)?,
            RedirectGive::Other(g) => return Err(fail("redirect.give", format!("{g:?} is not something a redirect gives that this version knows"))),
        }
        if let Some(s) = &self.state {
            check_text("redirect.state", s, MAX_ID)?;
        }
        if let Some(u) = &self.redirect_uri {
            check_text("redirect.redirect_uri", u, MAX_TEXT)?;
        }
        Ok(())
    }
}

/// The session of an account, which the add-on holds (EXT-171, ADR-0072 decision 1): the access token and, when the server gave one, the refresh token, and
/// the passphrase of the encrypted store. The host keeps them in the add-on keyring layer and hands them back to the add-on of that name in `account/open`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSecret {
    pub access_token: ChatSecret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<ChatSecret>,
    pub store_key: ChatSecret,
}

impl Validate for SessionSecret {
    fn validate(&self) -> Result<(), ValidationError> {
        check_secret("session.access_token", &self.access_token)?;
        if let Some(r) = &self.refresh_token {
            check_secret("session.refresh_token", r)?;
        }
        check_secret("session.store_key", &self.store_key)
    }
}

/// The params of `account/open` (feature `session-secret`): the account's record and, when it signed in before, its session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOpen {
    pub account: String,
    /// `@ada:example.org`.
    pub user_id: String,
    /// The address of the homeserver.
    pub homeserver: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// None: no session yet (the account signs in first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionSecret>,
}

impl Validate for AccountOpen {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("account.open.account", &self.account)?;
        check_id("account.open.user_id", &self.user_id)?;
        check_text("account.open.homeserver", &self.homeserver, MAX_TEXT)?;
        if let Some(d) = &self.device_id {
            check_id("account.open.device_id", d)?;
        }
        self.session.as_ref().map_or(Ok(()), Validate::validate)
    }
}

/// The params of `account/close`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountClose {
    pub account: String,
}

impl Validate for AccountClose {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("account.close.account", &self.account)
    }
}

/// The params of `account/session` (add-on to host): the session after a sign-in or a refresh, which the host stores; `device_id` is the device the server gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSession {
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub session: SessionSecret,
}

impl Validate for AccountSession {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("account.session.account", &self.account)?;
        if let Some(d) = &self.device_id {
            check_id("account.session.device_id", d)?;
        }
        self.session.validate()
    }
}

open_enum! {
    /// Why a host is asked for (`net/allow`, feature `net-allow`, EXT-172): a host that goes on the account's list, or the target of a redirect that the client
    /// did not follow because the host is not on it. The host words its question by it.
    NetAllowReason {
        Grant = "grant",
        Redirect = "redirect",
    }
}

fn reason_grant() -> NetAllowReason {
    NetAllowReason::Grant
}

/// The params of `net/allow` (feature `net-allow`, EXT-172): a host the add-on learned while the account is open (a delegation `.well-known`, the account
/// service, a media host), or the target of a redirect. The host checks it with the broker's rules before the next `net/connect` and answers
/// [`NetAllowAnswer`] (an empty answer is a plain yes), or an error of the code [`NET_ALLOW_REFUSED`] that says why. For a redirect the host turns it into
/// its question "Allow redirects to …"; the add-on does not wait, it fails the request at once ("asks first") and learns the answer for the next try.
/// The three added fields are optional and older hosts ignore them: `reason` (default `grant`), `from` (the `host:port` the request was sent on from, for a
/// redirect) and `with_body` (the redirect was a 307 or 308 of a request that has a body, which is only sent on when the person says the target is the
/// server's new address).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetAllow {
    pub account: String,
    pub host: String,
    pub port: u16,
    #[serde(default = "reason_grant")]
    pub reason: NetAllowReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_body: bool,
}

impl NetAllow {
    /// A host that goes on the account's list.
    pub fn grant(account: &str, host: &str, port: u16) -> NetAllow {
        NetAllow { account: account.to_string(), host: host.to_string(), port, reason: NetAllowReason::Grant, from: None, with_body: false }
    }

    /// The target of a redirect from `from` (`host:port`).
    pub fn redirect(account: &str, host: &str, port: u16, from: &str, with_body: bool) -> NetAllow {
        NetAllow { account: account.to_string(), host: host.to_string(), port, reason: NetAllowReason::Redirect, from: Some(from.to_string()), with_body }
    }
}

/// The answer to `net/allow`: yes. `as_address` says the person gave the host as **the new address of the server** (the one answer that lets a request with a
/// body be sent on, SEC-066); an empty object is a plain yes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetAllowAnswer {
    #[serde(default)]
    pub as_address: bool,
}

impl Validate for NetAllow {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("net.allow.account", &self.account)?;
        check_text("net.allow.host", &self.host, 253)?;
        if self.host.is_empty() || self.host.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '@' | '?' | '#')) {
            return Err(fail("net.allow.host", "is not a host name or an address"));
        }
        if self.port == 0 {
            return Err(fail("net.allow.port", "is 0"));
        }
        if let NetAllowReason::Other(r) = &self.reason {
            return Err(fail("net.allow.reason", format!("{r:?} is not a reason that this version knows")));
        }
        if let Some(from) = &self.from {
            check_text("net.allow.from", from, 300)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "chat_session_tests.rs"]
mod tests;
