//! The rules of the Matrix crate (BUILD-054, BUILD-056, EXT-171, EXT-173, EXT-178, EXT-179): it depends on the protocol crate and external crates
//! only, it has no keyring, no loopback listener and no program of its own, it reads and writes only its data folder, it reaches the network only
//! through the route of EXT-173, and its manifest is a valid manifest that says what the specs say.

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, FieldKind, Manifest};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

// spec: EXT-179, BUILD-056
#[test]
fn ext_179_the_crate_depends_on_the_protocol_crate_and_external_crates_only() {
    let doc: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-matrix"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    assert!(deps.contains(&"shale-source-protocol".to_string()) && deps.contains(&"matrix-sdk".to_string()));
    let shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    let mut shale: Vec<&str> = shale.iter().map(|d| d.as_str()).collect();
    shale.sort_unstable();
    shale.dedup();
    assert_eq!(shale, ["shale-addon-sdk", "shale-fsio", "shale-source-protocol"], "an add-on depends on no Shale crate but the protocol, the SDK (EXT-250) and the file crate (#1366): {deps:?}");
    assert!(!deps.iter().any(|d| d.starts_with("shale-addon-") && d != "shale-addon-sdk"), "{deps:?}");
    for keyring in ["keyring", "secret-service", "oauth2", "reqwest"] {
        assert!(!deps.iter().any(|d| d == keyring), "{keyring}: the crate keeps no secret itself and reaches reqwest through the SDK");
    }
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-matrix"]);
}

/// The source files of the crate that are not tests: `src/*.rs` but the test files, without their `#[cfg(test)]` modules and without their comments,
/// which may name what the code must not do.
fn sources() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(root().join("src"))
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // `tests.rs`, `hostile.rs`, `testkit.rs`, `fake.rs` and `headless.rs` are compiled for tests (and the host's tests) only
            name.ends_with(".rs") && !name.ends_with("_tests.rs") && !["tests.rs", "hostile.rs", "testkit.rs", "fake.rs", "headless.rs"].contains(&name.as_str())
        })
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

// spec: EXT-179, EXT-171
#[test]
fn ext_179_the_crate_has_no_keyring_no_loopback_listener_no_browser_and_starts_no_program() {
    let files = sources();
    assert!(files.len() >= 15, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    for (name, text) in &files {
        for t in ["keyring::", "crate::secrets", "oauth_loopback", "opener::", "std::process::Command", "Command::new", "libc::", "unsafe "] {
            assert!(!text.contains(t), "{name} uses {t}: the host keeps the secrets and the browser, the helper starts no program");
        }
        // (the helper may end itself with an exit code)
        assert!(!text.contains("std::process") || ["main.rs", "files.rs", "service.rs"].contains(&name.as_str()), "{name}");
    }
}

// spec: EXT-179
#[test]
fn ext_179_the_crate_touches_files_only_in_its_data_folder_through_its_own_helpers_and_asks_the_system_for_no_folder() {
    // the files that may touch files at all: the data folder of the accounts, the spool, the helpers, the removal of a store and the forwarder's socket
    let may = ["accounts.rs", "files.rs", "service.rs", "hub.rs", "forward.rs"];
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "remove_file", "remove_dir", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink"];
    for (name, text) in sources() {
        if !may.contains(&name.as_str()) {
            for t in touches {
                assert!(!text.contains(t), "{name} uses {t}: only {may:?} reach the data folder");
            }
        }
        for t in ["home_dir", "temp_dir", "data_dir", "userdirs", "var_os(\"HOME\")"] {
            assert!(!text.contains(t), "{name} asks the system for the folder {t}: the data folder is the working directory the host gave");
        }
    }
}

// spec: EXT-173, EXT-179
#[test]
fn ext_173_no_code_opens_a_socket_but_the_forwarders_and_the_sdks_client_and_nothing_resolves_a_name_without_the_list() {
    for (name, text) in sources() {
        for t in ["TcpStream", "TcpListener", "UdpSocket", "std::net::Tcp"] {
            assert!(!text.contains(t), "{name} uses {t}: the helper reaches the network through the broker's endpoint only");
        }
        if !["forward.rs", "net.rs"].contains(&name.as_str()) {
            for t in ["UnixStream", "UnixListener", "lookup_host", "ToSocketAddrs"] {
                assert!(!text.contains(t), "{name} uses {t}: only the forwarder and the route of net.rs make connections");
            }
        }
    }
    // the broker's endpoint is named by one variable and the forwarder is unix only (Windows runs the add-on in process, EXT-178)
    let lib = fs::read_to_string(root().join("src/lib.rs")).unwrap();
    assert!(lib.contains("#[cfg(unix)]\npub mod forward;"));
    let net = fs::read_to_string(root().join("src/net.rs")).unwrap();
    assert!(net.contains("SHALE_BROKER_SOCKET"));
}

// spec: EXT-179, EXT-176, EXT-163
#[test]
fn ext_179_the_manifest_is_valid_asks_for_the_network_and_the_browser_and_declares_the_account_form_and_no_password() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!((m.id.as_str(), m.name.as_deref()), ("matrix", Some("Matrix")));
    assert_eq!((m.protocol.min.to_string(), m.protocol.max.to_string()), ("1.0".to_string(), "1.2".to_string()));
    assert!(m.capabilities.network && m.capabilities.oauth && m.capabilities.notify && m.capabilities.archive && !m.capabilities.programs, "{:?}", m.capabilities);
    assert_eq!(m.families.iter().map(|f| f.as_str()).collect::<Vec<_>>(), ["chat_event"]);
    assert!(m.credential.is_none(), "the browser has the password and the host keeps the session (EXT-171)");
    let s = m.account_schema.as_ref().expect("an account schema");
    assert_eq!(s.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["server", "legacy"]);
    assert!(s.fields.iter().all(|f| f.kind != FieldKind::Secret && f.kind != FieldKind::Password), "no password in the form");
    assert_eq!(shale_addon_matrix::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert_eq!(shale_addon_matrix::ID, m.id);
}

// spec: EXT-004, EXT-162, EXT-179
#[test]
fn ext_179_the_hello_lists_the_chat_features_and_the_hash_of_the_manifest_it_is_built_with() {
    use sha2::{Digest, Sha256};
    let h = shale_addon_matrix::server::hello();
    h.validate().unwrap();
    for f in feature::V1_2 {
        assert!(h.features.iter().any(|x| x == f), "{f}");
    }
    let hash: String = Sha256::digest(shale_addon_matrix::MANIFEST.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(h.extension.expect("who it is").manifest_hash, hash);
}
