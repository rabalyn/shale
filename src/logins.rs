//! The logins registry (EXT-194, #1237, #1023): one server and one user name, kept by the host, that add-ons which never see each other
//! can name. `[[logins]]` of `config.toml` holds `id`, `name`, `url` and `user`; the **password is in the keyring** under `shale/login/<id>`
//! (`secrets`), never in a file. An add-on's account that has a field of the kind `login` holds the id of one, and the host makes the
//! account's server and credentials from it (`extension/accounts/credential.rs`): the add-on is told the id and the name of the login and
//! the address as the account's `url`, never the password and never which other add-on uses the same login.
//!
//! This module is the data and its rules: the entry, the id made from a name, what is wrong with an entry, and the secret's three calls.
//! Which accounts use a login is the accounts' (`extension/accounts/logins.rs`), the form of a login is the settings'.

use crate::secret::Secret;
use serde::{Deserialize, Serialize};

/// The id of the field of an add-on's account that names a login (the kind `login` of the account schema, EXT-194). The credential of the
/// manifest reads the account's login from the field of this id.
pub const FIELD: &str = "login";

/// The most characters of an id made from a name.
const MAX_ID: usize = 40;

/// One login of the registry: what is stored in the settings file. The password is not here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
    /// A plain slug (`a-z`, `0-9`, `-`) made by the host from the name when the login is made, never changed: accounts and the keyring name it.
    pub id: String,
    /// What the login is called in the windows ("Work Nextcloud").
    pub name: String,
    /// The address of the server (`https://dav.example.com`).
    pub url: String,
    /// The user name; empty for a server that needs no login.
    pub user: String,
}

/// The slug of a name: lower-case letters and digits, other runs of characters one `-`; `login` for a name with none.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let cut: String = out.trim_end_matches('-').chars().take(MAX_ID).collect();
    let cut = cut.trim_end_matches('-');
    if cut.is_empty() {
        "login".to_string()
    } else {
        cut.to_string()
    }
}

/// A new id for a login called `name` that no entry of `taken` has: the slug, then `-2`, `-3`, ...
pub fn new_id(name: &str, taken: &[Login]) -> String {
    let base = slug(name);
    if !taken.iter().any(|l| l.id == base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken.iter().any(|l| l.id == *id)).unwrap_or(base)
}

/// The login with this id.
pub fn find<'a>(logins: &'a [Login], id: &str) -> Option<&'a Login> {
    logins.iter().find(|l| l.id == id)
}

impl Login {
    /// What is wrong with the login, in a sentence for the form; none when it can be saved. `others` are the other logins (a name is used once).
    pub fn problem(&self, others: &[&Login]) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("The login needs a name.".into());
        }
        if others.iter().any(|o| o.name.trim().eq_ignore_ascii_case(self.name.trim())) {
            return Some("Another login has this name.".into());
        }
        if let Err(e) = crate::http_curl::check_url(self.url.trim().trim_end_matches('/')) {
            return Some(format!("The address: {e}."));
        }
        None
    }

    /// The address without a trailing slash.
    pub fn base(&self) -> String {
        self.url.trim().trim_end_matches('/').to_string()
    }
}

/// The password of the login `id` from the keyring (`shale/login/<id>`); none when there is none. Blocking: a keyring may ask for a password.
pub fn secret(id: &str) -> Option<Secret> {
    crate::secrets::login_secret(id)
}

/// Keeps the password of the login `id` in the keyring (read back), or says why not: the value is then kept nowhere, never in a file.
pub fn store(id: &str, password: &str) -> Result<(), String> {
    if crate::secrets::set_login_secret(id, password) {
        return Ok(());
    }
    Err(if crate::secrets::keyring_available() {
        "The system keyring did not take the password (was the unlock refused?), so it was not saved.".to_string()
    } else {
        "There is no system keyring on this computer, so the password was not saved: passwords of logins are never written to a file.".to_string()
    })
}

/// Removes the password of the login `id` at once. Tests use it to clean up the pretend keyring: a login that is removed in the window is noted
/// (`secrets::leaving::Leaving::note_login`), and its password goes once the settings file holds the registry without it (CFG-096, #1547).
#[cfg(test)]
pub fn clear(id: &str) {
    crate::secrets::clear_login_secret(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(id: &str, name: &str) -> Login {
        Login { id: id.into(), name: name.into(), url: "https://dav.example.com".into(), user: "ada".into() }
    }

    // spec: EXT-194
    #[test]
    fn ext_194_the_id_is_a_plain_slug_of_the_name_and_a_taken_id_gets_a_number() {
        assert_eq!(new_id("Work Nextcloud", &[]), "work-nextcloud");
        assert_eq!(new_id("  Büro / Dav!! ", &[]), "b-ro-dav", "any run of other characters is one dash");
        assert_eq!(new_id("日本", &[]), "login", "a name with no letter or digit has the id login");
        let taken = vec![login("work", "Work"), login("work-2", "Work again")];
        assert_eq!(new_id("Work", &taken), "work-3");
        assert_eq!(new_id("Home", &taken), "home");
        assert!(new_id(&"x".repeat(200), &[]).len() <= MAX_ID);
        assert_eq!(find(&taken, "work-2").map(|l| l.name.as_str()), Some("Work again"));
        assert!(find(&taken, "nobody").is_none());
    }

    // spec: EXT-194
    #[test]
    fn ext_194_a_login_needs_a_name_nobody_else_has_and_an_address_that_can_be_used() {
        let ok = login("a", "Work");
        assert_eq!(ok.problem(&[]), None);
        assert!(Login { name: " ".into(), ..ok.clone() }.problem(&[]).unwrap().contains("name"));
        let other = login("b", "work");
        assert!(ok.problem(&[&other]).unwrap().contains("Another login"), "a name is used once, in any case");
        assert!(Login { url: "ftp://x".into(), ..ok.clone() }.problem(&[]).unwrap().contains("address"));
        assert!(Login { url: String::new(), ..ok.clone() }.problem(&[]).unwrap().contains("address"));
        assert_eq!(Login { url: "https://dav.example.com/".into(), ..ok }.base(), "https://dav.example.com");
    }

    // spec: EXT-194
    #[test]
    fn ext_194_the_password_is_in_the_keyring_under_the_login_id_and_never_in_the_entry() {
        let l = login("keyring-login-test", "Keyring");
        assert!(secret(&l.id).is_none());
        store(&l.id, "pw-1").unwrap();
        assert_eq!(secret(&l.id).as_ref().map(Secret::expose), Some("pw-1"));
        // the entry is the keyring's `shale/login` of the id, and another login never shares it
        assert_eq!(crate::secrets::raw_lookup_for_test("shale/login", &l.id, "password").as_ref().map(Secret::expose), Some("pw-1"));
        assert!(secret("keyring-login-other").is_none());
        // the entry written to the settings file has no password in it
        let text = serde_json::to_string(&l).unwrap();
        assert!(!text.contains("pw-1") && !text.contains("password"), "{text}");
        clear(&l.id);
        assert!(secret(&l.id).is_none());
        // a keyring that refuses says so, and nothing is kept
        let refused = login("no-keyring-login", "Refused");
        assert!(store(&refused.id, "pw").unwrap_err().contains("keyring"));
        assert!(secret(&refused.id).is_none());
    }
}

#[cfg(test)]
mod scan_tests {
    fn rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                rs_files(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }

    // spec: EXT-194, EXT-018
    #[test]
    fn ext_194_no_crate_of_an_add_on_or_of_the_protocol_names_the_keyring_entries_of_the_logins() {
        let mut files = Vec::new();
        rs_files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates"), &mut files);
        assert!(files.len() > 20, "the crates are found ({})", files.len());
        let entry = ["shale", "login"].join("/");
        let named: Vec<_> = files.iter().filter(|f| std::fs::read_to_string(f).is_ok_and(|t| t.contains(&entry))).collect();
        assert!(named.is_empty(), "only the host reads the entries `{entry}/<id>`: {named:?}");
    }
}
