//! The draw.io add-on is not in `shale` on Linux and macOS (DIO-096, ADR-0083, EXT-107, #1118; the guard of the diagram helper, as `typst_feature.rs` is the one of the
//! Typst compiler). On those systems the add-on is the helper program `shale-source-drawio` in its sandbox; only Windows links the add-on's crate, to serve it in process
//! until the sandboxes are verified (#1046). No file of the host's diagram module (`src/extension/diagram/`) names an add-on (ADR-0083). The checks read `Cargo.toml`,
//! `Cargo.lock`, the workflow and the sources as text, so they need no network and no build.

use std::fs;
use std::path::{Path, PathBuf};

const CRATE: &str = "shale-addon-drawio";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_toml(path: &str) -> toml::Value {
    let text = fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    toml::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The names of the dependencies in a table (`dependencies`, `dev-dependencies`, `build-dependencies`) of `table`.
fn names(table: &toml::Value, kind: &str) -> Vec<String> {
    table.get(kind).and_then(toml::Value::as_table).map(|t| t.keys().cloned().collect()).unwrap_or_default()
}

/// The Rust files below `dir`.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

// spec: DIO-096
#[test]
fn dio_096_only_the_table_for_windows_names_the_drawio_add_on_and_the_lock_file_has_it_once() {
    let manifest = read_toml("Cargo.toml");
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        assert!(!names(&manifest, kind).iter().any(|n| n == CRATE), "[{kind}] names {CRATE}: on Linux and macOS `shale` has none of the add-on");
    }
    let targets = manifest.get("target").and_then(toml::Value::as_table).expect("[target.*]");
    let mut linked = Vec::new();
    for (cfg, table) in targets {
        for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if names(table, kind).iter().any(|n| n == CRATE) {
                linked.push(format!("{cfg} {kind}"));
            }
        }
    }
    assert_eq!(linked, ["cfg(windows) dependencies"], "Windows serves the helper in process (DIO-096), nothing else links the crate");
    let lock = read_toml("Cargo.lock");
    let packages = lock.get("package").and_then(toml::Value::as_array).expect("[[package]]");
    let shale = packages.iter().find(|p| p.get("name").and_then(toml::Value::as_str) == Some("shale")).expect("the package shale");
    let deps: Vec<&str> = shale.get("dependencies").and_then(toml::Value::as_array).expect("its dependencies").iter().filter_map(toml::Value::as_str).collect();
    assert_eq!(deps.iter().filter(|d| **d == CRATE).count(), 1, "{deps:?}");
}

// spec: DIO-096
#[test]
fn dio_096_no_source_of_shale_but_the_launchers_names_the_add_on_and_no_file_of_the_diagram_module_does() {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let crate_path = concat!("shale_addon_", "drawio");
    for file in files {
        let rel = file.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        let code: String = fs::read_to_string(&file).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        if rel != "src/extension/app/launchers.rs" {
            assert!(!code.contains(crate_path), "{rel} names the add-on's crate: only the launchers do");
        }
        if rel.starts_with("src/extension/diagram/") {
            let lower = code.to_lowercase();
            assert!(!lower.contains("drawio") && !lower.contains("draw.io"), "{rel} names an add-on: the diagram module knows file formats from manifests alone (ADR-0083)");
        }
    }
}

// spec: DIO-095
#[test]
fn dio_095_the_add_on_is_a_workspace_member_and_the_macos_bundle_checks_its_helper_and_manifest() {
    let manifest = read_toml("Cargo.toml");
    let workspace = manifest.get("workspace").expect("[workspace]");
    for key in ["members", "default-members"] {
        let list: Vec<&str> = workspace.get(key).and_then(toml::Value::as_array).expect(key).iter().filter_map(toml::Value::as_str).collect();
        assert!(list.contains(&"crates/shale-addon-drawio"), "{key}: {list:?}");
    }
    let build = fs::read_to_string(root().join(".github/workflows/build.yml")).unwrap();
    for needle in [
        "test -x dist/Shale.app/Contents/MacOS/shale-source-drawio\n",
        "test -s dist/Shale.app/Contents/MacOS/shale-source-drawio.toml\n",
        "test -x \"$MOUNT/Shale.app/Contents/MacOS/shale-source-drawio\"\n",
        "test -s \"$MOUNT/Shale.app/Contents/MacOS/shale-source-drawio.toml\"\n",
    ] {
        assert!(build.contains(needle), "build.yml checks {needle}");
    }
}
