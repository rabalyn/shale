//! The rules of the LaTeX crate (BUILD-054, BUILD-056, EXT-267, EXT-277, ADR-0073): it depends on the protocol crate, the SDK and external crates only,
//! `runner.rs` is the only module that starts a program (and the only one with `unsafe` code), nothing opens a connection, and its manifest is a valid
//! manifest that declares one `latex` engine and asks for the capability `programs` and nothing else.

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

// spec: EXT-277, BUILD-056
#[test]
fn ext_277_the_crate_depends_on_the_protocol_crate_the_sdk_and_external_crates_only() {
    let doc = cargo_toml();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-latex"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    // the dependencies of a target (`[target.'cfg(unix)'.dependencies]`) are looked at the same way
    for target in doc.get("target").and_then(|t| t.as_table()).into_iter().flat_map(|t| t.values()) {
        for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
            for (name, value) in target.get(kind).and_then(|t| t.as_table()).into_iter().flatten() {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    let mut shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    shale.sort();
    shale.dedup();
    assert_eq!(shale, ["shale-addon-sdk", "shale-fsio", "shale-source-protocol"], "an add-on depends on no Shale crate but the protocol, the SDK (EXT-254) and the file crate (#1366): {deps:?}");
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-latex"]);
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

// spec: EXT-277
#[test]
fn ext_277_only_the_runner_starts_a_program_and_only_the_runner_has_unsafe_code() {
    let files = sources();
    assert!(files.len() >= 7, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(files.iter().any(|f| f.0 == "runner.rs"));
    for (name, text) in &files {
        if name == "runner.rs" {
            continue;
        }
        // main.rs ends the process with an exit code; that is all it does with `std::process`
        for t in ["std::process", "Command", "unsafe ", "libc::", "spawn(", "env::var", "env_clear"].into_iter().filter(|t| name != "main.rs" || *t != "std::process") {
            assert!(!text.contains(t), "{name} uses {t}: only runner.rs starts a program (EXT-277)");
        }
    }
    let runner = &files.iter().find(|f| f.0 == "runner.rs").unwrap().1;
    for t in ["process_group(0)", "CREATE_NO_WINDOW", "env_clear()", "tex_bin.join(program)"] {
        assert!(runner.contains(t), "runner.rs lost {t}");
    }
    assert!(!runner.contains("std::fs") && !runner.contains("\"sh\"") && !runner.contains("\"cmd\""), "the runner starts programs of the TeX folder, through no shell");
    let main_text = fs::read_to_string(root().join("src").join("main.rs")).unwrap();
    assert_eq!(main_text.matches("std::process").count(), 1);
}

// spec: EXT-277
#[test]
fn ext_277_the_crate_opens_no_connection_and_the_log_parser_and_the_server_touch_no_file() {
    for (name, text) in sources() {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket"] {
            assert!(!text.contains(t), "{name} uses {t}: an engine has no network");
        }
        if name == "log.rs" || name == "server.rs" || name == "runner.rs" || name == "lib.rs" {
            for t in ["std::fs", "File::", "OpenOptions", "remove_", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink"] {
                assert!(!text.contains(t), "{name} uses {t}: only folder.rs, confine.rs and compile.rs touch a file");
            }
        }
        // nothing links a file: the cache and the input are copied
        assert!(!text.contains("hard_link") && !text.contains("symlink("), "{name}");
    }
}

// spec: EXT-267, EXT-277
#[test]
fn ext_277_the_manifest_is_valid_declares_one_latex_engine_and_asks_for_programs_only() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!(m.id, "latex");
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert!(m.capabilities.programs && !m.capabilities.network && !m.capabilities.oauth && !m.capabilities.notify, "{:?}", m.capabilities);
    assert_eq!(m.engines.len(), 1);
    let e = &m.engines[0];
    assert_eq!((e.id.as_str(), e.name.as_str()), ("latex", "LaTeX"));
    assert_eq!((e.output.clone(), e.accepts.clone()), (EngineOutput::Pdf, EngineAccepts::Latex));
    assert!(e.limits.wall_seconds <= 600 && e.limits.wall_seconds >= 60, "{:?}", e.limits);
    assert!(m.importers.is_empty() && m.note_layout.is_none() && m.account_schema.is_none() && m.actions.is_empty(), "an engine has no account, no importer and no layout of its own");
    assert_eq!(shale_addon_latex::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
}

// spec: EXT-272
#[test]
fn ext_272_the_manifest_declares_the_catalogue_folder_and_the_package_has_its_index() {
    let m = manifest();
    let decl = m.catalogue.expect("the manifest declares the catalogue of template sets");
    let index = root().join(&decl.dir).join("index.toml");
    let text = fs::read_to_string(&index).unwrap_or_else(|e| panic!("{}: {e}", index.display()));
    let table: toml::Table = text.parse().unwrap();
    let entries = table["entries"].as_array().expect("the index lists its entries");
    assert!(!entries.is_empty());
    for e in entries {
        let id = e["id"].as_str().unwrap();
        for file in ["upstream.toml", "catalogue.toml", "settings.toml"] {
            assert!(root().join(&decl.dir).join(id).join(file).is_file(), "{id}/{file}");
        }
    }
}
