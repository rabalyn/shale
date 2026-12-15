//! The rules of the DokuWiki crate (BUILD-054, BUILD-056, EXT-102, EXT-107, EXT-143, EXT-144, EXT-146): it depends on the protocol crate and
//! external crates only, it has no path into the vault (it reads the folder it is given and writes into the output folder it is given, and
//! nothing else), no network and no program, and its manifest is a valid manifest that declares one importer and asks for nothing.

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ArchiveKind, InputKind, Manifest};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

// spec: EXT-143, BUILD-056
#[test]
fn ext_143_the_crate_depends_on_the_protocol_crate_and_external_crates_only() {
    let doc: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-dokuwiki"));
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
    // the protocol crate, the add-on SDK (EXT-254) and the pure domain helper crates of EXT-253 (BUILD-056), no other Shale crate
    let allowed = ["shale-source-protocol", "shale-addon-sdk", "shale-fsio", "shale-tzrule", "shale-ical", "shale-dav", "shale-people"];
    assert!(shale.iter().all(|d| allowed.contains(&d.as_str())), "an add-on depends on no Shale crate but the protocol and the helper crates: {deps:?}");
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-dokuwiki"]);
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

// spec: EXT-146, EXT-102
#[test]
fn ext_146_only_the_source_and_import_modules_touch_a_file_and_the_crate_never_asks_the_system_for_a_folder() {
    let files = sources();
    assert!(files.len() >= 8, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "remove_file", "remove_dir", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink", "std::os"];
    for (name, text) in &files {
        // `source.rs` reads the input folder, `import.rs` writes the files of the output folder; every path is given to them
        if name == "source.rs" || name == "import.rs" {
            continue;
        }
        for t in touches {
            assert!(!text.contains(t), "{name} uses {t}: only source.rs (reads the input) and import.rs (writes the output) touch a file");
        }
    }
    for (name, text) in &files {
        for t in ["current_dir", "home_dir", "temp_dir", "var_os", "env::var", "data_dir()"] {
            assert!(!text.contains(t), "{name} asks the system for a folder ({t}): the folders are given in `importer/run`");
        }
    }
    // writes only through the output folder: no file is made but below `output`
    let import = &files.iter().find(|f| f.0 == "import.rs").unwrap().1;
    assert!(import.contains("output.join") && !import.contains("remove_"), "import.rs only makes files below the output folder and removes none");
}

// spec: EXT-107, EXT-146
#[test]
fn ext_146_the_crate_opens_no_connection_and_starts_no_program_and_has_no_unsafe_code() {
    for (name, text) in sources() {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "std::process::Command", "Command::new", "unsafe ", "libc::"] {
            assert!(!text.contains(t), "{name} uses {t}: an importer has no network and starts no program");
        }
        assert!(!text.contains("std::process") || name == "main.rs", "{name}");
    }
}

// spec: EXT-143, EXT-144
#[test]
fn ext_144_the_manifest_is_valid_declares_one_importer_and_asks_for_no_capability() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!(m.id, "dokuwiki");
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth && !m.capabilities.notify, "{:?}", m.capabilities);
    assert!(m.default_enabled, "the add-on ships switched on, so the importer works out of the box (EXT-144)");
    assert_eq!(m.importers.len(), 1);
    let i = &m.importers[0];
    assert_eq!((i.id.as_str(), i.input, i.cli_alias.as_deref(), i.network), ("import", InputKind::FolderOrArchive, Some("dokuwiki"), false));
    assert_eq!(i.archive, [ArchiveKind::Tar, ArchiveKind::TarGz, ArchiveKind::Tgz]);
    assert_eq!(i.menu_label, "Import a DokuWiki…");
    assert!(m.note_layout.is_none() && m.account_schema.is_none() && m.actions.is_empty(), "an importer has no account and no layout of its own");
    // what the helper is built with is the file
    assert_eq!(shale_addon_dokuwiki::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
}
