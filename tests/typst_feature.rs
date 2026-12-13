//! The Typst compiler is not in `shale` on Linux (EXT-229, ADR-0073, #1026, #1118; the guard of the Typst add-on, as `matrix_feature.rs` is the one of the Matrix client). The
//! compiler is the engine of the Typst add-on (`crates/shale-addon-typst`, a helper program); `shale` keeps the writer, the templates and the export. Only Windows and macOS link
//! the add-on's crate, to run it in process until their sandboxes are verified (ADR-0073 decision 8, #1046). The checks read `Cargo.toml`, `Cargo.lock` and the sources as
//! text, so they need no network and no build.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_toml(path: &str) -> toml::Value {
    let text = fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    toml::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The crates of the Typst compiler: none of them may be a dependency of `shale` in any table.
const COMPILER_CRATES: [&str; 4] = ["typst", "typst-layout", "typst-pdf", "typst-assets"];

/// The names of the dependencies in a table (`dependencies`, `dev-dependencies`, `build-dependencies`) of `table`.
fn names(table: &toml::Value, kind: &str) -> Vec<String> {
    table.get(kind).and_then(toml::Value::as_table).map(|t| t.keys().cloned().collect()).unwrap_or_default()
}

/// The `[target.<cfg>.<kind>]` tables of the manifest: the cfg and the names in it.
fn target_tables(manifest: &toml::Value, kind: &str) -> Vec<(String, Vec<String>)> {
    let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) else { return Vec::new() };
    targets.iter().map(|(cfg, table)| (cfg.clone(), names(table, kind))).collect()
}

fn is_typst(name: &str) -> bool {
    name == "typst" || name.starts_with("typst-") || name == "shale-addon-typst"
}

// spec: EXT-229
#[test]
fn ext_229_the_cargo_feature_typst_is_gone_and_no_compiler_crate_is_a_dependency_of_shale() {
    let manifest = read_toml("Cargo.toml");
    let features = manifest.get("features").and_then(toml::Value::as_table).expect("[features]");
    assert!(!features.contains_key("typst"), "the cargo feature `typst` is gone: the compiler is an add-on");
    // (there is no default feature any more: the Matrix client was the last one)
    let default: Vec<&str> = features.get("default").and_then(toml::Value::as_array).map(|d| d.iter().filter_map(toml::Value::as_str).collect()).unwrap_or_default();
    assert!(!default.iter().any(|f| f.contains("typst")), "{default:?}");
    for kind in ["dependencies", "build-dependencies"] {
        let found: Vec<String> = names(&manifest, kind).into_iter().filter(|n| is_typst(n)).collect();
        assert!(found.is_empty(), "[{kind}] names {found:?}: on Linux `shale` has no Typst crate");
    }
    // the compiler crates themselves are in no table at all, not even for a test or another system
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let tables = std::iter::once(("[all]".to_string(), names(&manifest, kind))).chain(target_tables(&manifest, kind));
        for (cfg, found) in tables {
            let found: Vec<String> = found.into_iter().filter(|n| COMPILER_CRATES.contains(&n.as_str())).collect();
            assert!(found.is_empty(), "{cfg} {kind} names the compiler crates {found:?}: they belong to crates/shale-addon-typst");
        }
    }
}

// spec: EXT-229
#[test]
fn ext_229_only_the_tables_for_windows_and_macos_name_the_typst_add_on_and_a_test_may() {
    let manifest = read_toml("Cargo.toml");
    let mut linked = 0;
    for (cfg, found) in target_tables(&manifest, "dependencies") {
        let typst: Vec<&String> = found.iter().filter(|n| is_typst(n)).collect();
        if typst.is_empty() {
            continue;
        }
        linked += 1;
        assert_eq!(cfg, "cfg(not(target_os = \"linux\"))", "the add-on's crate is linked on Windows and macOS only, not on Linux: {typst:?}");
        assert_eq!(typst.iter().map(|n| n.as_str()).collect::<Vec<_>>(), ["shale-addon-typst"], "only the add-on's crate, not a compiler crate");
    }
    assert_eq!(linked, 1, "Windows and macOS run the engine in process (ADR-0073 decision 8)");
    // the tests run the add-on in process and read Typst's parser; neither is in the program
    let dev = names(&manifest, "dev-dependencies");
    assert!(dev.iter().any(|n| n == "shale-addon-typst") && dev.iter().any(|n| n == "typst-syntax"), "{dev:?}");
}

// spec: EXT-229
#[test]
fn ext_229_the_lock_file_gives_shale_no_compiler_crate_besides_the_ones_for_tests() {
    let lock = read_toml("Cargo.lock");
    let packages = lock.get("package").and_then(toml::Value::as_array).expect("[[package]]");
    let shale = packages.iter().find(|p| p.get("name").and_then(toml::Value::as_str) == Some("shale")).expect("the package shale");
    let deps: Vec<&str> = shale.get("dependencies").and_then(toml::Value::as_array).expect("its dependencies").iter().filter_map(toml::Value::as_str).collect();
    let typst: Vec<&&str> = deps.iter().filter(|d| is_typst(d.split(' ').next().unwrap_or_default())).collect();
    // (the lock lists the dependencies of every table: the add-on's crate for Windows and macOS and for the tests, and the parser for the tests)
    assert_eq!(typst, [&"shale-addon-typst", &"typst-syntax"], "{deps:?}");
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

// spec: EXT-229
#[test]
fn ext_229_no_source_of_shale_uses_the_compiler_and_the_cfg_of_the_feature_is_gone() {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    // (the test of the parser, `src/pdf/typst/math_safety_tests.rs`, reads `typst_syntax`: the parser only, in a test)
    let (pdf, layout, krate, feature) = (concat!("typst", "_pdf"), concat!("typst", "_layout"), concat!("use ", "typst::"), concat!("feature = \"", "typst\""));
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for forbidden in [pdf, layout, krate, feature] {
            assert!(!text.contains(forbidden), "{} names {forbidden}", file.display());
        }
    }
}

// spec: EXT-229
#[test]
fn ext_229_the_add_on_has_the_compiler_and_the_packages_ship_its_helper() {
    let add_on = read_toml("crates/shale-addon-typst/Cargo.toml");
    let deps = names(&add_on, "dependencies");
    for krate in ["typst", "typst-layout", "typst-pdf"] {
        assert!(deps.iter().any(|d| d == krate), "the add-on's crate has {krate}");
    }
    // the macOS bundle checks the helper and its manifest, and every Linux package carries them (the add-on is one of the shipped helpers, EXT-083, EXT-106)
    let build = fs::read_to_string(root().join(".github/workflows/build.yml")).unwrap();
    for needle in ["Contents/MacOS/shale-source-typst\"", "Contents/MacOS/shale-source-typst.toml\""] {
        assert!(build.contains(needle), "build.yml checks {needle}");
    }
}
