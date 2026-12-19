//! The rules of the forge crate (BUILD-054, BUILD-056, FRG-001, FRG-002, FRG-003, FRG-005): it depends on the protocol crate, the SDK and external crates only, its binary is the
//! helper `shale-source-forge`, and its manifest is a valid manifest that says what the specs say: no capability, a bearer token, the API host of GitHub as the account's own
//! server, and the fields of an account.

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

// spec: FRG-001, BUILD-056
#[test]
fn frg_001_the_crate_depends_on_the_protocol_crate_the_sdk_and_external_crates_only_and_its_binary_is_the_helper() {
    let doc: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-forge"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    let shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    assert!(shale.iter().all(|d| ["shale-source-protocol", "shale-addon-sdk"].contains(&d.as_str())), "no Shale crate but the protocol and the SDK: {deps:?}");
    assert!(deps.contains(&"shale-source-protocol".to_string()) && deps.contains(&"shale-addon-sdk".to_string()));
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-forge"]);
    assert!(root().join("build.rs").is_file(), "the build puts the manifest next to the helper (EXT-106)");
    assert!(fs::read_to_string(root().join("build.rs")).unwrap().contains("shale-source-forge.toml"));
}

// spec: FRG-007, FRG-201, FRG-002, FRG-003, FRG-005, EXT-094, EXT-104
#[test]
fn frg_003_the_manifest_is_valid_asks_for_no_network_and_declares_the_bearer_credential_and_the_fields_of_an_account() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!((m.id.as_str(), m.name.as_deref(), m.version.as_str()), ("forge", Some("Forges"), env!("CARGO_PKG_VERSION")), "the manifest and the crate are of one version");
    assert_eq!((m.protocol.min.to_string(), m.protocol.max.to_string()), ("1.0".to_string(), "1.3".to_string()));
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth, "it reaches the forges only through the host (FRG-002): {:?}", m.capabilities);
    assert!(m.families.is_empty() && m.sinks.is_empty() && m.engines.is_empty(), "the views are the host's, and only Follow makes notes (FRG-203)");
    // FRG-203: the notes of Follow are the layout notes of the host, found by the account and the id and owned by the prefix `forge-`
    let layout = m.note_layout.as_ref().expect("a layout of the notes of Follow");
    assert_eq!(
        (layout.identity_keys.as_slice(), layout.owned_prefixes.as_slice(), layout.hash_key.as_deref(), layout.source_url_key.as_deref()),
        (&["forge-account".to_string(), "forge-id".to_string()][..], &["forge-".to_string()][..], Some("forge-hash"), Some("forge-url"))
    );
    assert!(layout.owned_keys.is_empty() && m.note_layouts.is_empty(), "one family, owned by its prefix alone");
    // FRG-202, FRG-204: the prefix `g` of the search and of the completion
    assert_eq!((m.search_prefix.as_deref(), m.link_assist.as_deref()), (Some("g"), Some("g")));
    // FRG-204: the two settings that are not of an account, by the names the window reads
    let settings = m.settings_schema.as_ref().expect("a settings schema");
    assert_eq!(settings["order"], serde_json::json!(["link_prefix", "link_label"]));
    assert_eq!((settings["properties"]["link_prefix"]["title"].as_str(), settings["properties"]["link_label"]["title"].as_str()), (Some("Prefix after [["), Some("Label of links")), "the guide and the messages name them by these words");
    assert_eq!((&settings["properties"]["link_label"]["enum"], &settings["properties"]["link_label"]["default"]), (&serde_json::json!(["short", "title"]), &serde_json::json!("short")));
    // FRG-005, FRG-004: the token is the host's, as `Authorization: Bearer`; github.com is served by api.github.com
    let c = m.credential.as_ref().expect("a credential declaration");
    assert_eq!((c.field.as_str(), &c.scheme), ("token", &CredentialScheme::Bearer));
    assert_eq!(c.own_hosts.get("github.com").map(String::as_str), Some("api.github.com"));
    assert!(c.hosts.is_empty() && c.own_hosts.len() == 1);
    // EXT-104: the form
    let s = m.account_schema.as_ref().expect("an account schema");
    let field = |id: &str| s.fields.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no field {id}"));
    assert_eq!(s.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["token", "kind", "repos", "poll_minutes", "write"], "the poll interval is the reserved field of the host's scheduler (EXT-310)");
    assert_eq!((field("poll_minutes").kind.clone(), field("poll_minutes").default.clone()), (FieldKind::Number, Some(serde_json::json!(5))), "five minutes unless the person says otherwise (FRG-201)");
    assert_eq!((field("token").kind.clone(), field("token").required), (FieldKind::Secret, true));
    assert_eq!(field("kind").kind, FieldKind::Text);
    assert_eq!(field("repos").kind, FieldKind::List);
    assert_eq!(field("repos").fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["name"]);
    assert_eq!((field("write").kind.clone(), field("write").default.clone(), field("write").label.as_str()), (FieldKind::Checkbox, Some(serde_json::json!(false)), "May write"), "the write permission is off by default (FRG-007)");
    assert_eq!(m.actions.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect::<Vec<_>>(), [("check", "Check the account")]);
    // what the helper is built with is the file
    assert_eq!(shale_addon_forge::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
}

// spec: FRG-100, EXT-004
#[test]
fn frg_100_the_hello_of_the_helper_lists_protocol_1_3_the_forge_feature_and_the_manifests_id_and_version() {
    let h = shale_addon_forge::server::hello();
    h.validate().unwrap();
    assert!(h.features.iter().any(|f| f == feature::FORGE) && h.features.iter().any(|f| f == feature::ACCOUNT_SCHEMA) && h.features.iter().any(|f| f == feature::CREDENTIAL_STORED), "{:?}", h.features);
    assert_eq!(h.protocol.iter().max().map(ToString::to_string).as_deref(), Some("1.3"));
    let e = h.extension.unwrap();
    assert_eq!((e.id.as_str(), e.version.as_str()), (manifest().id.as_str(), manifest().version.as_str()));
}
