//! The rules of the Typst crate (BUILD-054, BUILD-056, EXT-220, EXT-224, ADR-0073): it depends on the protocol crate and external crates
//! only, it reads only the input folder and writes only `out.pdf` in the output folder, it has no network and no program, and its manifest is
//! a valid manifest that declares one engine and asks for nothing.

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{EngineAccepts, EngineOutput, Manifest};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

fn cargo_toml() -> toml::Table {
    fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap()
}

// spec: EXT-220, BUILD-056
#[test]
fn ext_220_the_crate_depends_on_the_protocol_crate_and_external_crates_only() {
    let doc = cargo_toml();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-typst"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    let mut shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    // the SDK is a dependency and, with its testing kit, a dev-dependency
    shale.sort();
    shale.dedup();
    assert_eq!(shale, ["shale-addon-sdk", "shale-fsio", "shale-source-protocol"], "an add-on depends on no Shale crate but the protocol, the SDK (EXT-254) and the file crate (#1366): {deps:?}");
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-typst"]);
}

/// The source files of the crate that are not tests, without their comments.
fn sources() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(root().join("src"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs") && !e.file_name().to_string_lossy().ends_with("_tests.rs"))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read_to_string(e.path()).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")))
        .collect();
    out.sort();
    out
}

// spec: EXT-224
#[test]
fn ext_224_only_the_folder_and_compile_modules_touch_a_file_and_the_crate_never_asks_the_system_for_a_folder() {
    let files = sources();
    assert!(files.len() >= 6, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "remove_file", "remove_dir", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink", "std::os"];
    for (name, text) in &files {
        // `folder.rs` reads the input folder, `compile.rs` writes `out.pdf` below the output folder; every path is given to them
        if name == "folder.rs" || name == "compile.rs" {
            continue;
        }
        for t in touches {
            assert!(!text.contains(t), "{name} uses {t}: only folder.rs (reads the input) and compile.rs (writes the output) touch a file");
        }
    }
    for (name, text) in &files {
        for t in ["current_dir", "home_dir", "temp_dir", "var_os", "env::var", "data_dir()"] {
            assert!(!text.contains(t), "{name} asks the system for a folder ({t}): the folders are given in `engine/compile`");
        }
    }
    let compile = &files.iter().find(|f| f.0 == "compile.rs").unwrap().1;
    assert!(compile.contains("out_dir.join(OUT_FILE)") && !compile.contains("remove_") && !compile.contains("create_dir"), "compile.rs only makes the one file below the output folder and removes none");
    let folder = &files.iter().find(|f| f.0 == "folder.rs").unwrap().1;
    assert!(!folder.contains("File::create") && !folder.contains("fs::write") && !folder.contains("create_dir") && !folder.contains("remove_"), "folder.rs reads only");
}

// spec: EXT-224
#[test]
fn ext_224_the_crate_opens_no_connection_and_starts_no_program_and_has_no_unsafe_code() {
    for (name, text) in sources() {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "std::process::Command", "Command::new", "unsafe ", "libc::"] {
            assert!(!text.contains(t), "{name} uses {t}: an engine has no network and starts no program");
        }
        assert!(!text.contains("std::process") || name == "main.rs", "{name}");
    }
}

// spec: EXT-220
#[test]
fn ext_220_the_manifest_is_valid_declares_one_engine_and_asks_for_no_capability() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!(m.id, "typst");
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth && !m.capabilities.notify, "{:?}", m.capabilities);
    assert_eq!(m.engines.len(), 1);
    let e = &m.engines[0];
    assert_eq!((e.id.as_str(), e.name.as_str()), ("typst", "Typst"));
    assert_eq!((e.output.clone(), e.accepts.clone()), (EngineOutput::Pdf, EngineAccepts::Typst));
    assert_eq!((e.limits.wall_seconds, e.limits.max_pages, e.limits.max_bytes), (60, 2000, 512 * 1024 * 1024));
    assert!(m.importers.is_empty() && m.note_layout.is_none() && m.account_schema.is_none() && m.actions.is_empty(), "an engine has no account, no importer and no layout of its own");
    // what the helper is built with is the file
    assert_eq!(shale_addon_typst::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
}

// spec: EXT-221
#[test]
fn ext_221_the_version_engine_check_reports_is_the_one_of_the_typst_dependency() {
    let doc = cargo_toml();
    for name in ["typst", "typst-layout", "typst-pdf"] {
        assert_eq!(doc["dependencies"][name].as_str(), Some(shale_addon_typst::COMPILER_VERSION), "{name}");
    }
}
