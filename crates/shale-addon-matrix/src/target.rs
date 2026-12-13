//! What a person types to sign in (CHAT-200): a Matrix user ID (`@alice:example.org`), a server name
//! (`example.org`) or the address of a homeserver (`https://matrix.example.org`).
//!
//! Only `https` is accepted (CHAT-201): a server name is always reached over `https`, an address must say
//! `https://`. (In a test an `http://` address on this computer is accepted too, for the pretend servers.)

use matrix_sdk::reqwest::Url;
use matrix_sdk::ruma::{ServerName, UserId};

/// A sign-in target, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// What the client is built from: a server name (the client looks up `.well-known`) or a homeserver address.
    pub server: String,
    /// The user ID the person typed, if they typed one: the account service is told (a hint for its login page).
    pub user_id: Option<String>,
}

/// Read what the person typed. The error says what is wrong, in words.
///
/// `allow_local_http` lets an address with `http` to `127.0.0.1` or `localhost` through, for the pretend servers of a
/// test; the window and the command line pass `false` (CHAT-201: Shale never signs in over an unencrypted connection).
pub fn parse(input: &str, allow_local_http: bool) -> Result<Target, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Type a Matrix user ID like @alice:example.org, or the name of a server.".to_string());
    }
    if input.starts_with('@') {
        let user = UserId::parse(input).map_err(|_| format!("“{input}” is not a Matrix user ID (it looks like @alice:example.org)."))?;
        return Ok(Target { server: user.server_name().to_string(), user_id: Some(user.to_string()) });
    }
    if input.contains("://") {
        return Ok(Target { server: address(input, allow_local_http)?, user_id: None });
    }
    ServerName::parse(input).map_err(|_| format!("“{input}” is not a Matrix server name (it looks like example.org) or user ID."))?;
    Ok(Target { server: input.to_string(), user_id: None })
}

/// A homeserver address: `https`, a host, no user name or password in it, no query or fragment.
fn address(input: &str, allow_local_http: bool) -> Result<String, String> {
    let url = Url::parse(input).map_err(|_| format!("“{input}” is not a valid address."))?;
    let local_test = allow_local_http && url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost"));
    if url.scheme() != "https" && !local_test {
        return Err("The address of the server must start with https://: Shale never signs in over an unencrypted connection.".to_string());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(format!("“{input}” has no server name in it."));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("The address must not contain a user name or a password.".to_string());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The address must be the server alone, without a query or a fragment.".to_string());
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-200
    #[test]
    fn chat_200_a_user_id_a_server_name_and_an_address_are_read() {
        let user = parse(" @alice:matrix.example.org ", false).unwrap();
        assert_eq!(user, Target { server: "matrix.example.org".into(), user_id: Some("@alice:matrix.example.org".into()) });
        assert_eq!(parse("@alice:example.org:8448", false).unwrap().server, "example.org:8448", "a port belongs to the name");
        assert_eq!(parse("example.org", false).unwrap(), Target { server: "example.org".into(), user_id: None });
        assert_eq!(parse("https://matrix.example.org/", false).unwrap().server, "https://matrix.example.org");
        assert_eq!(parse("https://matrix.example.org:8448", false).unwrap().server, "https://matrix.example.org:8448");
    }

    // spec: CHAT-200, CHAT-201
    #[test]
    fn chat_201_only_https_and_clean_addresses_are_taken() {
        for bad in ["", "   ", "@alice", "not a server", "http://matrix.example.org", "ftp://example.org", "https://", "https://alice:secret@example.org", "https://example.org/?a=b", "https://example.org/#x", "javascript://x"] {
            assert!(parse(bad, false).is_err(), "{bad:?} must be refused");
        }
        assert!(parse("http://matrix.example.org", false).unwrap_err().contains("https://"));
        // the exception that only a test asks for: the pretend servers on this computer
        assert_eq!(parse("http://127.0.0.1:8008", true).unwrap().server, "http://127.0.0.1:8008");
        assert!(parse("http://192.168.1.2:8008", true).is_err(), "not any other host");
        assert!(parse("http://matrix.example.org", true).is_err(), "not any other host");
    }

    // spec: CHAT-201
    #[test]
    fn chat_201_the_production_path_refuses_http_even_to_this_computer() {
        for local in ["http://127.0.0.1:8008", "http://localhost:8008", "http://127.0.0.1", "http://[::1]:8008"] {
            let why = parse(local, false).unwrap_err();
            assert!(why.contains("https://") && why.contains("never signs in over an unencrypted connection"), "{local}: {why}");
        }
        // the whole sign-in path of the window passes `false`: its configuration has no way to turn this on
        assert!(!crate::Config::new(std::path::PathBuf::new(), crate::testkit::services(std::path::Path::new(""))).allow_local_http());
    }
}
