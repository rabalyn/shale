//! The rules of the draw.io crate (BUILD-054, BUILD-056, DIO-001, DIO-094, DIO-095, DEV-038): it depends on external crates, the protocol crate, the SDK and the
//! file crate only; the reader and the scene read or write no file (bytes in, values out), and of the server only `input.rs` reads the one diagram file and only
//! `output.rs` writes, and only new files of the output folder; nothing opens a connection, starts a program or asks the system for anything; nothing calls an
//! unbounded inflate or the plain roxmltree parser, and nothing unwraps or panics on purpose; and its manifest is the valid manifest of a view-only file format.

use shale_addon_drawio::server::{hello, FORMAT, ID};
use shale_addon_drawio::Limits;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_file_formats, Manifest, MAX_DISPLAY_ITEMS};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn cargo_toml() -> toml::Table {
    fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap()
}

/// The `.rs` files below `dir`, folders included, sorted.
fn rust_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The source files of the crate that are not test code, without their comment lines: `(name, text)`; the name is the path below `src`.
fn sources() -> Vec<(String, String)> {
    let src = root().join("src");
    let mut paths = Vec::new();
    rust_files(&src, &mut paths);
    let mut out: Vec<(String, String)> = paths
        .into_iter()
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            !name.ends_with("_tests.rs") && name != "testkit.rs"
        })
        .map(|p| {
            let name = p.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            (name, fs::read_to_string(&p).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n"))
        })
        .collect();
    out.sort();
    out
}

// spec: DIO-001, DIO-094, BUILD-056
#[test]
fn dio_001_the_crate_depends_on_external_crates_the_protocol_crate_the_sdk_and_the_file_crate_only_and_has_the_one_helper() {
    let doc = cargo_toml();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-drawio"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    // the one target table: `libc` makes the FIFO of a test on Unix
    let targets = doc["target"].as_table().unwrap();
    assert_eq!(targets.keys().map(String::as_str).collect::<Vec<_>>(), ["cfg(unix)"]);
    let unix = targets["cfg(unix)"].as_table().unwrap();
    assert_eq!(unix.keys().map(String::as_str).collect::<Vec<_>>(), ["dev-dependencies"]);
    assert_eq!(unix["dev-dependencies"].as_table().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["libc"]);
    let mut shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    shale.sort();
    shale.dedup();
    assert_eq!(shale, ["shale-addon-sdk", "shale-fsio", "shale-source-protocol"], "an add-on depends on no Shale crate but the protocol, the SDK (EXT-250) and the file crate (#1366): {deps:?}");
    let own: Vec<&str> = doc["dependencies"].as_table().unwrap().keys().map(String::as_str).collect();
    assert_eq!(own, ["base64", "miniz_oxide", "roxmltree", "serde_json", "shale-addon-sdk", "shale-fsio", "shale-source-protocol"]);
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-drawio"]);
    assert_eq!(doc["lib"]["name"].as_str(), Some("shale_addon_drawio"));
}

/// The names of the files below `src` that may touch the file system, and with which calls: the safe read of the diagram and the new files of the output folder.
const FILE_MODULES: [&str; 2] = ["input.rs", "output.rs"];

// spec: DIO-001, DIO-094
#[test]
fn dio_094_the_reader_and_the_scene_touch_no_file_and_only_the_two_server_modules_do() {
    let files = sources();
    assert!(files.len() >= 30, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    for name in FILE_MODULES {
        assert!(files.iter().any(|f| f.0 == name), "{name} is a source");
    }
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "shale_fsio", "symlink_metadata"];
    for (name, text) in &files {
        if FILE_MODULES.contains(&name.as_str()) {
            continue;
        }
        for token in touches {
            assert!(!text.contains(token), "{name} uses {token}: only input.rs (reads the diagram) and output.rs (writes the output folder) touch a file; the reader and the scene take bytes and give values");
        }
    }
    let forbidden = [
        "std::net",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "std::process::Command",
        "Command::new",
        "std::env",
        "env::var",
        "current_dir",
        "home_dir",
        "temp_dir",
        "std::os",
        "std::thread",
        "thread::",
        "libc::",
        "unsafe ",
        "include_str!",
        "include_bytes!",
    ];
    for (name, text) in &files {
        for token in forbidden {
            assert!(!text.contains(token), "{name} uses {token}: this crate opens no connection, starts no program, reads no environment and has no unsafe code");
        }
        assert!(!text.contains("std::process") || name == "main.rs", "{name} uses std::process: only main.rs ends the process");
    }
}

// spec: DIO-065, DIO-094
#[test]
fn dio_065_nothing_is_written_but_new_files_of_the_output_folder_and_the_input_is_only_read() {
    let files = sources();
    let text = |n: &str| files.iter().find(|f| f.0 == n).map(|f| f.1.clone()).unwrap();
    // no file is replaced, changed, moved, removed or made a link, anywhere
    let writes =
        ["fs::write", "File::create", "OpenOptions", "remove_file", "remove_dir", "create_dir", "rename", "set_permissions", "hard_link", "fs::copy", "set_len", "write_atomic", "create_new_private", "copy_new", "symlink(", "append"];
    for (name, body) in &files {
        for token in writes {
            assert!(!body.contains(token), "{name} uses {token}: the helper only makes new files of the output folder");
        }
        // the one call that writes is the one that never replaces a file, and only the output module makes it
        assert_eq!(body.contains("create_new"), name == "output.rs", "{name}: `create_new` is the output module's");
    }
    assert!(text("output.rs").contains("shale_fsio::create_new_scratch(&dir.join(name), bytes)"), "a new file below the output folder, by a plain name");
    assert!(text("output.rs").contains("is_plain_name(name)"), "a name is checked to be one plain part first");
    let input = text("input.rs");
    assert!(input.contains("open_in_folder_no_follow") && input.contains("take(max.saturating_add(1))") && input.contains("meta.len() > max"), "the read is without a link, bounded before and while reading");
    assert!(!input.contains("output::") && !input.contains("write"), "input.rs reads only");
}

// spec: DIO-001
#[test]
fn dio_001_the_reader_and_the_scene_do_not_name_the_server() {
    for (name, text) in sources() {
        if name.starts_with("scene/") || ["container.rs", "model.rs", "xml.rs", "png.rs", "compress.rs", "label.rs", "style.rs", "links.rs", "geom.rs"].contains(&name.as_str()) {
            assert!(!text.contains("crate::server") && !text.contains("shale_addon_sdk") && !text.contains("serde_json"), "{name} is pure: the server is the only module that speaks the protocol");
        }
    }
}

// spec: DIO-015, DIO-012, DEV-038
#[test]
fn dio_015_xml_is_read_only_through_the_checked_parser_and_nothing_inflates_without_a_limit() {
    for (name, text) in sources() {
        assert!(!text.contains("Document::parse("), "{name} calls the plain roxmltree parser: use xml::parse_with (DEV-038)");
        assert!(!text.contains("decompress_to_vec(") && !text.contains("decompress_to_vec_zlib("), "{name} inflates without a limit");
        if name != "xml.rs" {
            assert!(!text.contains("roxmltree::Document") && !text.contains("parse_with_options"), "{name} parses XML by itself: only xml.rs does");
        }
    }
}

// spec: DIO-001
#[test]
fn dio_001_the_code_never_unwraps_or_panics_on_purpose() {
    for (name, text) in sources() {
        for token in [".unwrap()", ".expect(", "panic!(", "unreachable!(", "todo!(", "unimplemented!(", "assert!(", "assert_eq!("] {
            assert!(!text.contains(token), "{name} uses {token}: input never makes this crate panic");
        }
    }
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

/// The version of the workspace, which every first-party add-on has (FORGE-038).
fn workspace_version() -> String {
    let root_manifest: toml::Table = fs::read_to_string(root().join("..").join("..").join("Cargo.toml")).unwrap().parse().unwrap();
    root_manifest["workspace"]["package"]["version"].as_str().unwrap().to_string()
}

// spec: DIO-095, EXT-340, EXT-342
#[test]
fn dio_095_the_manifest_is_a_valid_manifest_with_one_view_only_file_format_and_asks_for_nothing() {
    let m = manifest();
    m.validate().unwrap();
    check_file_formats(&m.file_formats).expect("the host registers the format from the manifest alone");
    assert_eq!((m.id.as_str(), m.name.as_deref()), (ID, Some("draw.io")));
    assert!(m.default_enabled, "once installed it opens its files at once, as the Typst add-on does");
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth && !m.capabilities.notify, "{:?}", m.capabilities);
    assert!(m.engines.is_empty() && m.importers.is_empty() && m.note_layout.is_none() && m.account_schema.is_none() && m.actions.is_empty());
    assert_eq!(m.file_formats.len(), 1);
    let f = &m.file_formats[0];
    assert_eq!((f.id.as_str(), f.name.as_str()), (FORMAT, "draw.io"));
    assert_eq!(f.suffixes, [".drawio", ".dio", ".drawio.xml", ".drawio.svg", ".drawio.png"]);
    assert_eq!(f.xml_roots, ["mxfile", "mxGraphModel"]);
    assert_eq!(f.read_only_suffixes, [".drawio.svg", ".drawio.png"], "the two picture forms open read-only");
    assert_eq!((f.new_suffix.as_deref(), f.menu_label.as_deref()), (Some(".drawio"), Some("New draw.io diagram")));
    assert_eq!(f.external_name.as_deref(), Some("draw.io"));
    // the limits are the ones the reader runs with (DIO-010, EXT-360)
    assert_eq!((f.limits.max_bytes, f.limits.max_pages, f.limits.max_items), (Limits::STANDARD.file_bytes as u64, Limits::STANDARD.pages as u64, MAX_DISPLAY_ITEMS as u64));
}

// spec: DIO-095, EXT-341
#[test]
fn dio_095_the_longest_suffix_wins_and_the_plain_svg_and_png_stay_shales() {
    let m = manifest();
    let f = &m.file_formats[0];
    for (name, suffix) in [("Plan.drawio", ".drawio"), ("Plan.DIO", ".dio"), ("Plan.drawio.svg", ".drawio.svg"), ("plan.DrawIO.PNG", ".drawio.png"), ("Plan.drawio.XML", ".drawio.xml")] {
        assert_eq!(f.suffix_of(name), Some(suffix), "{name}");
        assert_eq!(f.is_read_only(suffix), [".drawio.svg", ".drawio.png"].contains(&suffix), "{name}");
    }
    for name in ["Plan.svg", "Plan.png", "Plan.xml", "Plan.md", "drawio", ".drawio"] {
        assert_eq!(f.suffix_of(name), None, "{name}");
    }
}

// spec: DIO-095, FORGE-038
#[test]
fn dio_095_the_manifest_the_hello_the_crate_and_the_workspace_are_of_one_version() {
    let m = manifest();
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert_eq!(m.version, workspace_version(), "the manifest has the version of the workspace, which scripts/make-tag.sh and make-release.sh bump");
    assert_eq!(cargo_toml()["package"]["version"]["workspace"].as_bool(), Some(true));
    let mut with_target = m;
    with_target.targets.push("x86_64-unknown-linux-gnu".into());
    assert_eq!(shale_addon_sdk::manifest::check(&with_target, &hello()), Vec::<String>::new(), "the manifest agrees with the hello and announces the feature `diagrams`");
}

// spec: DIO-095, EXT-106
#[test]
fn dio_095_the_build_puts_the_manifest_next_to_the_helper_under_its_name() {
    let build = fs::read_to_string(root().join("build.rs")).unwrap();
    assert!(build.contains("\"manifest.toml\"") && build.contains("\"shale-source-drawio.toml\""), "the manifest is copied beside the helper `shale-source-drawio`");
    assert!(!build.contains("typst"), "no other add-on's name");
}
