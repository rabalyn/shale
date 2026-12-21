//! The test-values file written by gaia-ansible (`~/.config/shale-test/matrix-env.env`).

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// A secret string: never printed, `Debug` shows a placeholder.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// How the tool gets a session of a test user. The mode is chosen by the env file: `SHALE_MATRIX_TEST_LOGIN=password` is the local stack of
/// `tests/matrix-env` (DEV-178), anything else (or nothing) is the homelab stack with its MAS admin API.
#[derive(Debug, Clone)]
pub enum Login {
    /// The Matrix Authentication Service's admin API makes personal sessions (the homelab stack).
    Mas { url: String, admin_client_id: String, admin_client_secret: Secret },
    /// The homeserver's own password login, with the password of each test user (`SHALE_MATRIX_TEST_<NAME>_PASSWORD`), by test name.
    Password { passwords: BTreeMap<String, Secret> },
}

/// The values of the stack the seeder needs.
#[derive(Debug, Clone)]
pub struct Env {
    pub homeserver: String,
    pub server_name: String,
    pub login: Login,
    /// test user name (`alice`) -> localpart on the server
    pub users: BTreeMap<String, String>,
}

/// `KEY=VALUE` lines, `#` comments, optional `export `, optional single or double quotes.
pub fn parse(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = [('"', '"'), ('\'', '\'')].iter().find_map(|(open, close)| value.strip_prefix(*open).and_then(|v| v.strip_suffix(*close))).unwrap_or(value);
        map.insert(key.trim().to_string(), value.to_string());
    }
    map
}

impl Env {
    pub fn from_map(map: &BTreeMap<String, String>) -> Result<Env> {
        let get = |key: &str| -> Result<String> {
            match map.get(&format!("SHALE_MATRIX_TEST_{key}")) {
                Some(v) if !v.is_empty() => Ok(v.clone()),
                _ => bail!("SHALE_MATRIX_TEST_{key} is missing in the test-values file"),
            }
        };
        let mut users = BTreeMap::new();
        for name in ["alice", "bob", "carol"] {
            users.insert(name.to_string(), get(&format!("{}_USER", name.to_uppercase()))?);
        }
        let login = if map.get("SHALE_MATRIX_TEST_LOGIN").map(String::as_str) == Some("password") {
            let mut passwords = BTreeMap::new();
            for name in ["alice", "bob", "carol"] {
                passwords.insert(name.to_string(), Secret::new(get(&format!("{}_PASSWORD", name.to_uppercase()))?));
            }
            Login::Password { passwords }
        } else {
            Login::Mas { url: get("MAS_URL")?.trim_end_matches('/').to_string(), admin_client_id: get("ADMIN_CLIENT_ID")?, admin_client_secret: Secret::new(get("ADMIN_CLIENT_SECRET")?) }
        };
        Ok(Env { homeserver: get("HOMESERVER")?.trim_end_matches('/').to_string(), server_name: get("SERVER_NAME")?, login, users })
    }

    pub fn load(path: &Path) -> Result<Env> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read the test-values file {}", path.display()))?;
        Env::from_map(&parse(&text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# comment\n\
        SHALE_MATRIX_TEST_HOMESERVER=https://hs.example/\n\
        export SHALE_MATRIX_TEST_SERVER_NAME=\"hs.example\"\n\
        SHALE_MATRIX_TEST_MAS_URL='https://auth.example'\n\
        SHALE_MATRIX_TEST_ALICE_USER=alice\n\
        SHALE_MATRIX_TEST_BOB_USER=bob\n\
        SHALE_MATRIX_TEST_CAROL_USER=carol\n\
        SHALE_MATRIX_TEST_ADMIN_CLIENT_ID=abc\n\
        SHALE_MATRIX_TEST_ADMIN_CLIENT_SECRET=s3cret=with=equals\n\
        \n\
        not a line\n";

    #[test]
    fn parses_quotes_comments_and_equals_in_values() {
        let map = parse(SAMPLE);
        assert_eq!(map["SHALE_MATRIX_TEST_SERVER_NAME"], "hs.example");
        assert_eq!(map["SHALE_MATRIX_TEST_MAS_URL"], "https://auth.example");
        assert_eq!(map["SHALE_MATRIX_TEST_ADMIN_CLIENT_SECRET"], "s3cret=with=equals");
        assert!(!map.contains_key("not a line"));
    }

    #[test]
    fn builds_the_env_and_hides_the_secret() {
        let env = Env::from_map(&parse(SAMPLE)).unwrap();
        assert_eq!(env.homeserver, "https://hs.example");
        assert_eq!(env.users["carol"], "carol");
        let Login::Mas { url, admin_client_secret, .. } = &env.login else { panic!("the homelab stack is the default mode") };
        assert_eq!((url.as_str(), admin_client_secret.expose()), ("https://auth.example", "s3cret=with=equals"));
        assert!(!format!("{env:?}").contains("s3cret"));
    }

    // spec: DEV-178
    #[test]
    fn dev_178_the_password_mode_needs_a_password_for_each_user_and_no_mas() {
        let text = "SHALE_MATRIX_TEST_HOMESERVER=https://127.0.0.1:1\nSHALE_MATRIX_TEST_SERVER_NAME=x.test\nSHALE_MATRIX_TEST_LOGIN=password\n\
            SHALE_MATRIX_TEST_ALICE_USER=anna\nSHALE_MATRIX_TEST_BOB_USER=tom\nSHALE_MATRIX_TEST_CAROL_USER=grace\n\
            SHALE_MATRIX_TEST_ALICE_PASSWORD=pa\nSHALE_MATRIX_TEST_BOB_PASSWORD=pb\n";
        assert!(Env::from_map(&parse(text)).unwrap_err().to_string().contains("CAROL_PASSWORD"));
        let env = Env::from_map(&parse(&format!("{text}SHALE_MATRIX_TEST_CAROL_PASSWORD=pc\n"))).unwrap();
        let Login::Password { passwords } = &env.login else { panic!("password mode") };
        assert_eq!(passwords["bob"].expose(), "pb");
        assert!(!format!("{env:?}").contains("pb"));
    }

    #[test]
    fn a_missing_value_is_named() {
        let err = Env::from_map(&parse("SHALE_MATRIX_TEST_HOMESERVER=x")).unwrap_err();
        assert!(err.to_string().contains("ALICE_USER"), "{err}");
    }
}
