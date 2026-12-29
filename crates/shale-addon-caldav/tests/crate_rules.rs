//! The rules of the CalDAV crate (BUILD-054, BUILD-056, EXT-094, EXT-194, EXT-197, EXT-198): it depends on the protocol crate and
//! external crates only, it touches no file at all, it has no network of its own and sends no login, and its manifest is a valid
//! manifest that says what the specs say.

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, CredentialScheme, FieldKind, Manifest};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

// spec: EXT-197, BUILD-056
#[test]
fn ext_197_the_crate_depends_on_the_protocol_crate_and_external_crates_only() {
    let doc: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-caldav"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    assert!(deps.contains(&"shale-source-protocol".to_string()));
    let shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    // the protocol crate and the pure domain helper crates of EXT-253 (BUILD-056), no other Shale crate
    let allowed = ["shale-source-protocol", "shale-addon-sdk", "shale-tzrule", "shale-ical", "shale-dav", "shale-people"];
    assert!(shale.iter().all(|d| allowed.contains(&d.as_str())), "an add-on depends on no Shale crate but the protocol and the helper crates: {deps:?}");
    assert!(!deps.iter().any(|d| d.starts_with("shale-addon-") && d != "shale-addon-sdk"), "{deps:?}");
    // the binary is the helper of BUILD-054
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-caldav"]);
}

/// The source files of the crate that are not tests: `src/*.rs` but the `*_tests.rs` files, without their `#[cfg(test)]` modules and
/// without their comments, which may name what the code must not do.
fn sources() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(root().join("src"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs") && !e.file_name().to_string_lossy().ends_with("_tests.rs"))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), strip(&fs::read_to_string(e.path()).unwrap())))
        .collect();
    out.sort();
    out
}

fn strip(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        if !line.trim_start().starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

// spec: EXT-197
#[test]
fn ext_197_no_code_of_the_crate_touches_a_file_or_asks_the_system_for_a_folder() {
    let files = sources();
    assert!(files.len() >= 10, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    // what writes, removes, moves or opens a file, or reaches a folder
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "remove_file", "remove_dir", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink", "std::os", "current_dir", "home_dir", "temp_dir", "var_os", "env::var"];
    for (name, text) in &files {
        for t in touches {
            assert!(!text.contains(t), "{name} uses {t}: the add-on keeps nothing in a file; the tags of a calendar are the token the host stores");
        }
    }
}

// spec: EXT-197, EXT-094
#[test]
fn ext_197_the_crate_opens_no_connection_starts_no_program_has_no_unsafe_code_and_sends_no_login() {
    for (name, text) in sources() {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "std::process::Command", "Command::new", "unsafe ", "libc::"] {
            assert!(!text.contains(t), "{name} uses {t}: the add-on reaches the server only through the host's `http/request`");
        }
        // (the helper may end itself with an exit code)
        assert!(!text.contains("std::process") || name == "main.rs", "{name}");
        // the login is the host's: no source of the add-on builds a header with it (the fake host and the pretend server stand in for the host and the server)
        if !name.starts_with("fake_") {
            for t in ["Authorization", "Basic ", "Bearer "] {
                assert!(!text.contains(t), "{name} names {t}: the host adds the login (EXT-094)");
            }
        }
    }
}

// spec: EXT-197, EXT-094, EXT-104, EXT-192, EXT-194
#[test]
fn ext_197_the_manifest_is_valid_asks_for_no_network_and_declares_the_login_as_the_credential_and_the_account_schema() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!((m.id.as_str(), m.name.as_deref()), ("caldav", Some("CalDAV")));
    assert_eq!(m.protocol.min.to_string(), "1.0");
    assert_eq!(m.protocol.max.to_string(), "1.1");
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth, "it reaches the server only through the host (EXT-197): {:?}", m.capabilities);
    assert!(m.default_enabled, "CalDAV ships with Shale and is on at first (EXT-199)");
    assert_eq!(m.families.iter().map(|f| f.as_str()).collect::<Vec<_>>(), ["icalendar"]);
    assert!(m.note_layout.is_none() && m.note_layouts.is_empty(), "the events are the calendar store's, not notes");
    // EXT-094, EXT-194: the credential is the login the account names: basic, from the registry, no secret field of its own
    let c = m.credential.as_ref().expect("a credential declaration");
    assert_eq!((c.field.as_str(), &c.scheme, c.user_field.as_deref()), ("login", &CredentialScheme::Basic, Some("login")));
    // EXT-104, EXT-194: the form: the login (a kind of its own, never a secret) and the optional address
    let s = m.account_schema.as_ref().expect("an account schema");
    let field = |id: &str| s.fields.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no field {id}"));
    assert_eq!(s.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["login", "address"]);
    assert_eq!((field("login").kind.clone(), field("login").required), (FieldKind::Login, true));
    assert_eq!((field("address").kind.clone(), field("address").required), (FieldKind::Text, false));
    assert!(s.fields.iter().all(|f| f.kind != FieldKind::Secret), "no password in the add-on's form: the login is the host's");
    assert_eq!(m.actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["check"]);
    // EXT-390, CAL-019: the check is a button of the form, which asks in a helper of its own with the login the form has chosen
    assert_eq!(m.actions.iter().filter(|a| a.account).map(|a| (a.id.as_str(), a.label.as_str())).collect::<Vec<_>>(), [("check", "Check the account")]);
    // what the helper is built with is the file
    assert_eq!(shale_addon_caldav::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert_eq!(shale_addon_caldav::ID, m.id);
}

// spec: EXT-004, EXT-192, EXT-197
#[test]
fn ext_197_the_hello_lists_the_features_of_the_move_and_the_hash_of_the_manifest_it_is_built_with() {
    use sha2::{Digest, Sha256};
    let h = shale_addon_caldav::server::hello();
    h.validate().unwrap();
    for f in [feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY, feature::ACCOUNT_SCHEMA, feature::CREDENTIAL_STORED, feature::HTTP_READ] {
        assert!(h.features.iter().any(|x| x == f), "{f}");
    }
    let info = h.extension.expect("who it is");
    let hash: String = Sha256::digest(shale_addon_caldav::MANIFEST.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!((info.id.as_str(), info.manifest_hash.as_str()), ("caldav", hash.as_str()));
}
