//! The rules of the crate and of its manifest (IMM-001, IMM-002, IMM-011).

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{CredentialScheme, FieldKind, Manifest};
use std::path::PathBuf;

fn file(name: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

fn manifest() -> Manifest {
    toml::from_str(&file("manifest.toml")).expect("manifest.toml is a manifest")
}

// spec: IMM-001
#[test]
fn imm_001_the_crate_has_one_helper_and_the_manifest_next_to_it() {
    let cargo: toml::Table = toml::from_str(&file("Cargo.toml")).unwrap();
    let ours: Vec<&String> = cargo["dependencies"].as_table().unwrap().keys().filter(|k| k.starts_with("shale")).collect();
    assert_eq!(ours, ["shale-addon-sdk", "shale-source-protocol"]);
    assert_eq!(cargo["bin"].as_array().unwrap()[0]["name"].as_str(), Some("shale-source-immich"));
    assert!(file("build.rs").contains("shale-source-immich.toml"));
    assert_eq!(shale_addon_immich::MANIFEST, file("manifest.toml"));
}

// spec: IMM-001
#[test]
fn imm_001_the_manifest_is_read_only_and_asks_for_no_network() {
    let m = manifest();
    assert_eq!((m.id.as_str(), m.name.as_deref(), m.version.as_str()), ("immich", Some("Immich"), env!("CARGO_PKG_VERSION")));
    assert!(m.read_only);
    assert_eq!(m.read_posts, ["/api/search/metadata", "/api/search/smart"]);
    assert!(!m.capabilities.network);
    assert_eq!(m.link_assist.as_deref(), Some("i"));
    let mut built = m;
    // the shipped file names no target: the build adds it for each platform
    built.targets.push("x86_64-unknown-linux-gnu".into());
    built.validate().expect("the manifest passes the protocol's checks");
}

// spec: IMM-002
#[test]
fn imm_002_the_form_has_the_key_and_search_by_content() {
    let m = manifest();
    let credential = m.credential.expect("a credential");
    assert_eq!((credential.field.as_str(), credential.scheme), ("api_key", CredentialScheme::ApiKey));
    let schema = m.account_schema.expect("an account schema");
    // the add-on only answers: nothing of it is synced (EXT-456)
    assert!(!schema.sync);
    let fields = schema.fields;
    let shown: Vec<(&str, &FieldKind)> = fields.iter().map(|f| (f.id.as_str(), &f.kind)).collect();
    assert_eq!(shown, [("api_key", &FieldKind::Secret), ("search_content", &FieldKind::Checkbox)]);
    assert_eq!(fields[1].default.as_ref().and_then(|d| d.as_bool()), Some(true));
    let help = fields[0].help.clone().unwrap_or_default();
    assert!(["asset.read", "asset.view", "asset.download"].iter().all(|p| help.contains(p)));
}

// spec: IMM-006
#[test]
fn imm_006_the_card_path_is_the_page_of_a_picture() {
    let source = manifest().link_source.expect("a link source");
    assert_eq!(source.card_paths, ["/photos/{id}"]);
    assert_eq!(source.insert.map(|i| i.label), Some("Picture from Immich".to_string()));
}

// spec: IMM-011
#[test]
fn imm_011_the_settings_are_the_prefix_the_size_and_the_location() {
    let text: toml::Table = toml::from_str(&file("manifest.toml")).unwrap();
    let properties = &text["settings_schema"]["properties"];
    assert!(properties["link_prefix"]["description"].as_str().unwrap().contains("[[{prefix}"));
    let words = |key: &str| properties[key]["enum"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect::<Vec<_>>();
    assert_eq!(words("picture_size"), ["original", "1024", "2048", "4096"]);
    assert_eq!(words("picture_location"), ["keep", "remove"]);
    assert_eq!((properties["picture_size"]["default"].as_str(), properties["picture_location"]["default"].as_str()), (Some("2048"), Some("remove")));
}
