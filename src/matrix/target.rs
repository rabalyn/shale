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
pub fn parse(input: &str) -> Result<Target, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Type a Matrix user ID like @alice:example.org, or the name of a server.".to_string());
    }
    if input.starts_with('@') {
        let user = UserId::parse(input).map_err(|_| format!("“{input}” is not a Matrix user ID (it looks like @alice:example.org)."))?;
        return Ok(Target { server: user.server_name().to_string(), user_id: Some(user.to_string()) });
    }
    if input.contains("://") {
        return Ok(Target { server: address(input)?, user_id: None });
    }
    ServerName::parse(input).map_err(|_| format!("“{input}” is not a Matrix server name (it looks like example.org) or user ID."))?;
    Ok(Target { server: input.to_string(), user_id: None })
}

/// A homeserver address: `https`, a host, no user name or password in it, no query or fragment.
fn address(input: &str) -> Result<String, String> {
    let url = Url::parse(input).map_err(|_| format!("“{input}” is not a valid address."))?;
    let local_test = cfg!(test) && url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost"));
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
        let user = parse(" @alice:matrix.example.org ").unwrap();
        assert_eq!(user, Target { server: "matrix.example.org".into(), user_id: Some("@alice:matrix.example.org".into()) });
        assert_eq!(parse("@alice:example.org:8448").unwrap().server, "example.org:8448", "a port belongs to the name");
        assert_eq!(parse("example.org").unwrap(), Target { server: "example.org".into(), user_id: None });
        assert_eq!(parse("https://matrix.example.org/").unwrap().server, "https://matrix.example.org");
        assert_eq!(parse("https://matrix.example.org:8448").unwrap().server, "https://matrix.example.org:8448");
    }

    // spec: CHAT-200, CHAT-201
    #[test]
    fn chat_201_only_https_and_clean_addresses_are_taken() {
        for bad in ["", "   ", "@alice", "not a server", "http://matrix.example.org", "ftp://example.org", "https://", "https://alice:secret@example.org", "https://example.org/?a=b", "https://example.org/#x", "javascript://x"] {
            assert!(parse(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(parse("http://matrix.example.org").unwrap_err().contains("https://"));
        // the exception of this test build: the pretend servers on this computer
        assert_eq!(parse("http://127.0.0.1:8008").unwrap().server, "http://127.0.0.1:8008");
        assert!(parse("http://192.168.1.2:8008").is_err(), "not any other host");
    }
}
