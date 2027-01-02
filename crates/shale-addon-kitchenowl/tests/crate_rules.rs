//! The rules of the crate and of its manifest (KOW-012 to KOW-014).

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{with_manifest_texts, CredentialScheme, FieldKind, Manifest};
use std::path::PathBuf;

fn file(name: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

/// The manifest as the host reads it: its keys resolved from the English file.
fn manifest() -> Manifest {
    let english = file("i18n/en.ftl");
    let value: serde_json::Value = toml::from_str(&file("manifest.toml")).expect("manifest.toml");
    let text = |key: &str| english.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()));
    let value = with_manifest_texts(value, &text).expect("every key of the manifest");
    serde_json::from_value(value).expect("manifest.toml is a manifest")
}

// spec: KOW-012
#[test]
fn kow_012_the_crate_has_one_helper_and_the_manifest_next_to_it() {
    let cargo: toml::Table = toml::from_str(&file("Cargo.toml")).unwrap();
    let ours: Vec<&String> = cargo["dependencies"].as_table().unwrap().keys().filter(|k| k.starts_with("shale")).collect();
    assert_eq!(ours, ["shale-addon-sdk", "shale-source-protocol"]);
    assert_eq!(cargo["bin"].as_array().unwrap()[0]["name"].as_str(), Some("shale-source-kitchenowl"));
    assert!(file("build.rs").contains("shale-source-kitchenowl.toml"));
    assert_eq!(shale_addon_kitchenowl::MANIFEST, file("manifest.toml"));
}

// spec: KOW-012, EXT-572, EXT-581
#[test]
fn kow_012_ext_572_what_the_host_reads_is_beside_the_built_helper_under_its_name() {
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_shale-source-kitchenowl"));
    let beside = helper.parent().expect("the folder of the helper");
    for (source, shipped) in [
        ("manifest.toml", "shale-source-kitchenowl.toml"),
        ("i18n/en.ftl", "shale-source-kitchenowl.i18n/en.ftl"),
        ("i18n/de.ftl", "shale-source-kitchenowl.i18n/de.ftl"),
        ("icons/pack/icons.json", "shale-source-kitchenowl.icons.json"),
        ("icons/pack/LICENSES.txt", "shale-source-kitchenowl.LICENSES.txt"),
    ] {
        assert_eq!(std::fs::read_to_string(beside.join(shipped)).unwrap(), file(source), "{shipped}");
    }
}

// spec: KOW-012
#[test]
fn kow_012_the_manifest_is_read_only_with_no_posts_and_no_network() {
    let m = manifest();
    assert_eq!((m.id.as_str(), m.name.as_deref(), m.version.as_str()), ("kitchenowl", Some("KitchenOwl"), env!("CARGO_PKG_VERSION")));
    assert!(m.read_only && m.read_posts.is_empty() && !m.capabilities.network);
    assert_eq!(m.languages, ["en", "de"]);
    assert_eq!(m.shared_lists.as_ref().map(|s| s.name.as_str()), Some("KitchenOwl"));
    assert_eq!(m.icon_pack.as_ref().map(|p| (p.file.as_str(), p.licences.as_str())), Some(("icons.json", "LICENSES.txt")));
    let mut built = m;
    built.targets.push("x86_64-unknown-linux-gnu".into());
    built.validate().expect("the manifest passes the protocol's checks");
}

// spec: KOW-024, EXT-593
#[test]
fn kow_024_the_manifest_names_the_three_writing_forms_and_no_other() {
    let lists = manifest().shared_lists.expect("shared lists");
    let forms: Vec<(&str, &str)> = lists.write.iter().map(|f| (f.method.as_str(), f.path.as_str())).collect();
    assert_eq!(forms, [("POST", "/api/shoppinglist/{id}/add-item-by-name"), ("PUT", "/api/shoppinglist/{id}/item/{id}"), ("DELETE", "/api/shoppinglist/{id}/item")]);
}

// spec: KOW-014
#[test]
fn kow_014_the_form_asks_for_a_token_that_is_sent_as_bearer_and_never_for_a_password() {
    let m = manifest();
    let credential = m.credential.expect("a credential");
    assert_eq!((credential.field.as_str(), credential.scheme), ("token", CredentialScheme::Bearer));
    let fields = m.account_schema.expect("an account schema").fields;
    assert_eq!(fields.iter().map(|f| (f.id.as_str(), &f.kind)).collect::<Vec<_>>(), [("token", &FieldKind::Secret)]);
    let help = fields[0].help.clone().unwrap_or_default();
    assert!(help.contains("does not expire") && help.contains("revoked"), "{help}");
}
