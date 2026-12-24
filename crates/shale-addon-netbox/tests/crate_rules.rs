//! The rules of the crate and of its manifest (NBX-001 to NBX-003, NBX-010).

use shale_addon_netbox::kinds::KINDS;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{CredentialScheme, FieldKind, Manifest};
use std::path::PathBuf;

fn file(name: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

fn manifest() -> Manifest {
    toml::from_str(&file("manifest.toml")).expect("manifest.toml is a manifest")
}

// spec: NBX-001
#[test]
fn nbx_001_the_crate_has_one_helper_and_the_manifest_next_to_it() {
    let cargo: toml::Table = toml::from_str(&file("Cargo.toml")).unwrap();
    let ours: Vec<&String> = cargo["dependencies"].as_table().unwrap().keys().filter(|k| k.starts_with("shale")).collect();
    assert_eq!(ours, ["shale-addon-sdk", "shale-source-protocol"]);
    assert_eq!(cargo["bin"].as_array().unwrap()[0]["name"].as_str(), Some("shale-source-netbox"));
    assert!(file("build.rs").contains("shale-source-netbox.toml"));
    assert_eq!(shale_addon_netbox::MANIFEST, file("manifest.toml"));
}

// spec: NBX-001
#[test]
fn nbx_001_the_manifest_is_read_only_and_asks_for_no_network() {
    let m = manifest();
    assert_eq!((m.id.as_str(), m.name.as_deref(), m.version.as_str()), ("netbox", Some("NetBox"), env!("CARGO_PKG_VERSION")));
    assert!(m.read_only);
    assert!(!m.capabilities.network);
    assert_eq!(m.link_assist.as_deref(), Some("n"));
    let mut built = m;
    // the shipped file names no target: the build adds it for each platform
    built.targets.push("x86_64-unknown-linux-gnu".into());
    built.validate().expect("the manifest passes the protocol's checks");
}

// spec: NBX-003
#[test]
fn nbx_003_the_token_is_sent_with_the_scheme_of_its_kind() {
    let credential = manifest().credential.expect("a credential");
    assert_eq!((credential.field.as_str(), credential.scheme, credential.bearer_prefix.as_deref()), ("token", CredentialScheme::AuthToken, Some("nbt_")));
}

// spec: NBX-006
#[test]
fn nbx_006_the_card_paths_are_the_pages_of_the_types() {
    let source = manifest().link_source.expect("a link source");
    let expected: Vec<String> = KINDS.iter().map(|k| format!("/{}/{{id}}/", k.path)).collect();
    assert_eq!(source.card_paths, expected);
}

// spec: NBX-002
#[test]
fn nbx_002_the_form_has_the_token_and_one_checkbox_for_each_type() {
    let schema = manifest().account_schema.expect("an account schema");
    // the add-on only answers: nothing of it is synced (EXT-456)
    assert!(!schema.sync);
    let secret = &schema.fields[0];
    assert_eq!((secret.id.as_str(), &secret.kind), ("token", &FieldKind::Secret));
    let help = secret.help.as_deref().unwrap_or_default();
    assert!(help.contains("without write permission is enough") && help.contains("\"view\" permission"), "{help}");
    let (fields, custom) = schema.fields[1..].split_at(KINDS.len());
    assert_eq!(custom.iter().map(|f| (f.id.as_str(), &f.kind)).collect::<Vec<_>>(), [("custom_fields", &FieldKind::List)]);
    let boxes: Vec<(&str, bool)> = fields.iter().map(|f| (f.id.as_str(), f.default.as_ref().and_then(|d| d.as_bool()) == Some(true))).collect();
    assert_eq!(boxes, KINDS.iter().map(|k| (k.setting, k.on_by_default)).collect::<Vec<_>>());
    assert!(fields.iter().all(|f| f.kind == FieldKind::Checkbox));
}

// spec: NBX-010
#[test]
fn nbx_010_the_prefix_is_a_setting_and_its_help_names_the_placeholder() {
    let text: toml::Table = toml::from_str(&file("manifest.toml")).unwrap();
    let prefix = &text["settings_schema"]["properties"]["link_prefix"];
    assert!(prefix["description"].as_str().unwrap().contains("[[{prefix}"));
}
