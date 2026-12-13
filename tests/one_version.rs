//! One version for Shale and every first-class add-on (FORGE-038, #1270, EXT-030): the root `Cargo.toml` holds it in
//! `[workspace.package] version`, every shipped crate says `version.workspace = true`, and the `manifest.toml` of each add-on has the
//! same `version`. Only the internal crates (never shipped) keep their own. The checks run on fixtures first, then on the real tree.

use std::fs;
use std::path::{Path, PathBuf};

/// The crates below `crates/` that are never shipped and keep their own version (`serde_yaml` keeps upstream's, `test-dir` is a test helper).
const INTERNAL: [&str; 2] = ["serde_yaml", "test-dir"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn table(text: &str) -> toml::Table {
    text.parse().expect("the file is TOML")
}

/// The workspace version of a root manifest, when it has one.
fn workspace_version(root_manifest: &toml::Table) -> Option<String> {
    root_manifest.get("workspace")?.get("package")?.get("version")?.as_str().map(String::from)
}

/// Whether a crate manifest says `version.workspace = true`.
fn uses_workspace_version(manifest: &toml::Table) -> bool {
    manifest.get("package").and_then(|p| p.get("version")).and_then(|v| v.get("workspace")).and_then(|w| w.as_bool()) == Some(true)
}

/// The violations of FORGE-038: the root manifest (the package `shale`), every crate `(folder name, Cargo.toml)` and every add-on
/// manifest `(folder name, manifest.toml)`.
fn violations(root_manifest: &toml::Table, crates: &[(String, toml::Table)], manifests: &[(String, toml::Table)]) -> Vec<String> {
    let mut out = Vec::new();
    let Some(version) = workspace_version(root_manifest) else {
        out.push("the root Cargo.toml has no [workspace.package] version".to_string());
        return out;
    };
    if !uses_workspace_version(root_manifest) {
        out.push("the package shale has a version of its own: say version.workspace = true".to_string());
    }
    for (folder, manifest) in crates.iter().filter(|(f, _)| !INTERNAL.contains(&f.as_str())) {
        if !uses_workspace_version(manifest) {
            out.push(format!("crates/{folder}/Cargo.toml has a version of its own: say version.workspace = true"));
        }
    }
    for (folder, manifest) in manifests {
        let own = manifest.get("version").and_then(|v| v.as_str());
        if own != Some(version.as_str()) {
            out.push(format!("crates/{folder}/manifest.toml has version {own:?}, the workspace version is {version}"));
        }
    }
    out
}

/// The folders of `crates/` with one parsed file each.
type Named = Vec<(String, toml::Table)>;

/// Every folder below `crates/`, sorted, with its `Cargo.toml` and, when it has one, its `manifest.toml`.
fn real_tree(root: &Path) -> (Named, Named) {
    let mut folders: Vec<String> = fs::read_dir(root.join("crates")).expect("crates/ is there").filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    folders.sort();
    let mut crates = Vec::new();
    let mut manifests = Vec::new();
    for folder in folders {
        let dir = root.join("crates").join(&folder);
        crates.push((folder.clone(), table(&fs::read_to_string(dir.join("Cargo.toml")).expect("every folder below crates/ is a crate"))));
        if let Ok(text) = fs::read_to_string(dir.join("manifest.toml")) {
            manifests.push((folder, table(&text)));
        }
    }
    (crates, manifests)
}

fn good() -> (toml::Table, Named, Named) {
    (
        table("[package]\nname = \"shale\"\nversion.workspace = true\n\n[workspace.package]\nversion = \"1.2.3\"\n"),
        vec![("shale-addon-a".into(), table("[package]\nname = \"shale-addon-a\"\nversion.workspace = true\n")), ("serde_yaml".into(), table("[package]\nname = \"serde_yaml\"\nversion = \"0.9.34+shale-adapter\"\n"))],
        vec![("shale-addon-a".into(), table("id = \"a\"\nversion = \"1.2.3\"\n"))],
    )
}

#[test]
fn forge_038_a_tree_with_one_version_has_no_violation() {
    let (root_manifest, crates, manifests) = good();
    assert_eq!(violations(&root_manifest, &crates, &manifests), Vec::<String>::new());
}

#[test]
fn forge_038_a_crate_with_a_version_of_its_own_is_found() {
    let (root_manifest, mut crates, manifests) = good();
    crates[0].1 = table("[package]\nname = \"shale-addon-a\"\nversion = \"0.1.0\"\n");
    let found = violations(&root_manifest, &crates, &manifests);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("crates/shale-addon-a/Cargo.toml"), "{found:?}");
}

#[test]
fn forge_038_the_shale_package_with_a_version_of_its_own_is_found() {
    let (_, crates, manifests) = good();
    let root_manifest = table("[package]\nname = \"shale\"\nversion = \"1.2.3\"\n\n[workspace.package]\nversion = \"1.2.3\"\n");
    assert_eq!(violations(&root_manifest, &crates, &manifests).len(), 1);
}

#[test]
fn forge_038_a_manifest_with_another_version_is_found() {
    let (root_manifest, crates, mut manifests) = good();
    manifests[0].1 = table("id = \"a\"\nversion = \"0.1.0\"\n");
    let found = violations(&root_manifest, &crates, &manifests);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("crates/shale-addon-a/manifest.toml"), "{found:?}");
}

#[test]
fn forge_038_a_root_without_a_workspace_version_is_found() {
    let (_, crates, manifests) = good();
    let root_manifest = table("[package]\nname = \"shale\"\nversion = \"1.2.3\"\n");
    assert_eq!(violations(&root_manifest, &crates, &manifests).len(), 1);
}

#[test]
fn forge_038_shale_and_every_first_class_add_on_carry_the_one_version() {
    let root = root();
    let root_manifest = table(&fs::read_to_string(root.join("Cargo.toml")).unwrap());
    let (crates, manifests) = real_tree(&root);
    assert!(manifests.len() >= 6, "the add-ons' manifests were not found: {:?}", manifests.iter().map(|m| &m.0).collect::<Vec<_>>());
    assert_eq!(violations(&root_manifest, &crates, &manifests), Vec::<String>::new());
}

#[test]
fn forge_038_the_internal_crates_are_the_only_ones_with_a_version_of_their_own() {
    let root = root();
    let (crates, _) = real_tree(&root);
    let own: Vec<&str> = crates.iter().filter(|(_, m)| !uses_workspace_version(m)).map(|(f, _)| f.as_str()).collect();
    assert_eq!(own, INTERNAL.to_vec(), "only the internal crates keep a version of their own");
}
