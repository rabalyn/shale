// spec: FRG-002
//! The guards of the crate (FRG-002, FRG-005, FRG-017, FRG-024): it has no HTTP client, no program, no file and no environment; it sets no login; its errors and logs hold
//! no secret and no body; it reads no other program's secrets. The checks read the source (without its test modules and its comments) and run a hostile session.

use crate::account::AccountConfig;
use crate::fake_server::REPO;
use crate::testkit::{item_params, list_params, rig, ACCOUNT};
use serde_json::json;
use shale_source_protocol::{AccountRecord, ForgeItemKind};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The source files of the crate that are not tests: `src/**.rs` but the `*_tests.rs` and `tests.rs` files, the test kit and the pretend forge.
fn sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut folders = vec![root().join("src")];
    while let Some(dir) = folders.pop() {
        for e in fs::read_dir(&dir).unwrap().flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                folders.push(path);
            } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "tests.rs" && !["testkit.rs", "fake_net.rs", "fake_server.rs", "fake_gitea.rs"].contains(&name.as_str()) {
                out.push((name, strip_comments(&fs::read_to_string(&path).unwrap())));
            }
        }
    }
    out.sort();
    out
}

/// A source without its `#[cfg(test)]` modules and without its comments (which may name what the code must not do).
fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("#[cfg(test)]") {
            break;
        }
        if !t.starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[test]
fn frg_002_the_crate_has_no_http_client_no_socket_no_program_and_no_file_and_its_manifest_asks_for_no_network() {
    let files = sources();
    assert!(files.len() >= 15, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    for (name, text) in &files {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "Command::new", "std::process::Command", "reqwest", "ureq", "hyper", "curl", "std::fs", "File::", "OpenOptions", "unsafe "] {
            assert!(!text.contains(t), "{name} uses {t}: every request goes out as `http/request` and the add-on touches nothing");
        }
        assert!(!text.contains("std::process") || name == "main.rs", "{name}");
    }
    let m: toml::Table = fs::read_to_string(root().join("manifest.toml")).unwrap().parse().unwrap();
    let caps = m["capabilities"].as_table().unwrap();
    assert!(caps.is_empty() || caps.values().all(|v| v.as_bool() == Some(false)), "no capability, above all no network: {caps:?}");
    let cargo: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    let deps: Vec<&str> = cargo["dependencies"].as_table().unwrap().keys().map(String::as_str).collect();
    assert_eq!(deps, ["base64", "serde", "serde_json", "shale-addon-sdk", "shale-source-protocol"], "no HTTP crate");
}

#[test]
fn frg_005_no_request_carries_a_login_and_a_token_the_host_sent_by_mistake_is_nowhere() {
    // the code never names a login header
    for (name, text) in sources() {
        for t in ["\"Authorization\"", "\"Cookie\"", "\"Proxy-Authorization\"", "\"PRIVATE-TOKEN\"", "Bearer "] {
            assert!(!text.contains(t), "{name} names {t}: the host adds the credential (EXT-094)");
        }
    }
    // a record that holds the token (a host that did not follow EXT-094) is not echoed, kept, sent or printed
    let canary = "ghp_CANARY0123456789abcdefghijklmnopqr";
    let record: AccountRecord = serde_json::from_value(json!({"name": "Work", "url": "https://github.com", "folder": "", "kind": "github", "token": canary, "write": false})).unwrap();
    let account = AccountConfig::from_record(ACCOUNT, &record).unwrap();
    assert!(!format!("{account:?}").contains(canary), "{account:?}");
    let r = rig();
    r.engine.set_account(account);
    r.engine.check(&*r.net, ACCOUNT).unwrap();
    let page = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 2)).unwrap();
    let item = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "33")).unwrap();
    r.engine.exec().run_pending();
    let everything = format!("{:?} {:?} {:?} {:?}", r.fake.requests(), r.fake.server(|s| s.headers_seen.clone()), r.fake.notices(), (serde_json::to_string(&page), serde_json::to_string(&item)));
    assert!(!everything.contains(canary) && !everything.contains("ghp_"), "{everything:.200}");
    assert!(everything.contains(REPO), "the session did run");
}

#[test]
fn frg_017_the_code_prints_and_logs_nothing_but_the_one_line_of_the_binary_and_an_error_holds_only_the_forges_cleaned_words() {
    for (name, text) in sources() {
        for t in ["println!", "eprintln!", "print!", "dbg!", "log::", "tracing::"] {
            assert!(!text.contains(t) || name == "main.rs", "{name} uses {t}");
        }
    }
    // the error of a forge that answers with hostile words: cleaned, short, and no body of an item in it
    let r = rig();
    r.fake.server(|s| s.failure = Some((422, "{\"message\": \"nope\\u202e\\u0007 words\"}".to_string())));
    let e = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "77")).unwrap_err();
    assert_eq!(e, crate::error::ForgeError::Status { code: 422, message: "nope words".into() });
    assert!(e.to_string().len() < 400 && !e.to_string().contains('\u{202E}') && !e.to_string().contains('\u{7}'), "{e}");
    let not_json = crate::parse::json(b"{\"title\": \"a private title\"").unwrap_err().to_string();
    assert!(!not_json.contains("private title"), "{not_json}");
}

#[test]
fn frg_024_the_crate_reads_no_other_programs_secrets_and_no_environment_variable() {
    for (name, text) in sources() {
        for t in ["hosts.yml", ".config/gh", "config.yml", "GH_TOKEN", "GITHUB_TOKEN", "GITLAB_TOKEN", "GITEA_TOKEN", ".netrc", "glab", "tea login", "std::env", "env::var", "home_dir", "keyring", "secret/get"] {
            assert!(!text.contains(t), "{name} names {t}: a token is pasted by the person into the account form (D8)");
        }
    }
}
