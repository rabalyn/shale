//! Why a request to a forge gave no answer, in words for the person (FRG-011, FRG-009, FRG-027). The words of the forge itself are cleaned (`sanitize::line`) and short; no
//! error holds a token (the add-on has none), a body or a title.

use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::ANSWER_TOO_BIG;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForgeError {
    /// The account's settings or a request's params are not usable.
    Setup(String),
    /// The forge refused the token (401).
    Unauthorized(String),
    /// The token may not do this (403 that is no rate limit).
    Forbidden(String),
    /// 404: the repository, the item or the endpoint is not there (or the token cannot see it).
    NotFound(String),
    /// The quota of the account is used up; the time is RFC 3339 when known.
    RateLimited { until: String, message: String },
    /// Any other status after the retries, with the forge's own words.
    Status { code: u16, message: String },
    /// No answer: not reachable, a certificate that is not trusted, a refusal of the host (in words).
    Network(String),
    /// An answer that is no answer of this kind of forge.
    Parse(String),
    /// An answer bigger than the add-on takes, or than the host hands on (FRG-280).
    TooLarge,
    /// A kind of forge or a call that is not built yet (FRG-027).
    NotBuilt(String),
    /// 404 or 410 of a job's log: the forge has no log of this job (any more) (EXT-416).
    NoLog,
    /// A search of `forge/act_lookup` that could not be finished: a request of it failed, or the forge holds more pages than the add-on follows. It says "still not known",
    /// never "not found" (FRG-189).
    Lookup(String),
}

/// `head`, and the forge's own words after it when it had some.
fn with(f: &mut fmt::Formatter<'_>, head: &str, message: &str) -> fmt::Result {
    if message.is_empty() {
        f.write_str(head)
    } else {
        write!(f, "{head} The forge says: {message}")
    }
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForgeError::Setup(m) | ForgeError::Network(m) | ForgeError::NotBuilt(m) | ForgeError::Lookup(m) => f.write_str(m),
            ForgeError::Unauthorized(m) => with(f, "The forge refused the token. Check that it is correct, not expired and has the scopes the forge needs.", m),
            ForgeError::Forbidden(m) => with(f, "The token may not do this.", m),
            ForgeError::NotFound(m) => with(f, "The forge does not have this (or the token cannot see it).", m),
            ForgeError::RateLimited { until, message } if until.is_empty() => with(f, "The rate limit of this account is used up.", message),
            ForgeError::RateLimited { until, message } => with(f, &format!("The rate limit of this account is used up; Shale asks again after {until}."), message),
            ForgeError::Status { code, message } => with(f, &format!("The forge answered with status {code}."), message),
            ForgeError::Parse(m) => write!(f, "The answer does not look like the forge's ({m}). Check the address and the kind of forge."),
            ForgeError::NoLog => f.write_str("The forge has no log of this job (any more)."),
            ForgeError::TooLarge => f.write_str("The forge's answer is too big for Shale to show."),
        }
    }
}

impl std::error::Error for ForgeError {}

impl ForgeError {
    /// The error as the protocol's: a setup problem is a bad request, anything else a failure of the add-on's work.
    pub fn rpc(&self) -> RpcError {
        let code = match self {
            ForgeError::Setup(_) => INVALID_PARAMS,
            ForgeError::TooLarge => ANSWER_TOO_BIG,
            _ => INTERNAL_ERROR,
        };
        RpcError::new(code, self.to_string())
    }
}

impl From<ForgeError> for RpcError {
    fn from(e: ForgeError) -> RpcError {
        e.rpc()
    }
}
