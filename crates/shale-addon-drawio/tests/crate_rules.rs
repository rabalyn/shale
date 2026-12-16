//! The rules of the draw.io reader crate (BUILD-054, BUILD-056, DIO-001, DEV-038): it depends on external crates only, its code never reads or
//! writes a file, opens a connection, starts a program or asks the system for anything, it never calls an unbounded inflate or the plain
//! roxmltree parser, and it never unwraps or panics on purpose. Bytes in, values out.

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

// spec: DIO-001, BUILD-056
#[test]
fn dio_001_the_crate_depends_on_external_crates_and_the_protocol_crate_only_and_has_no_binary_yet() {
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
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    let shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    assert_eq!(shale, ["shale-source-protocol"], "the display list is the protocol crate's data and nothing else of Shale is needed");
    let own: Vec<&str> = doc["dependencies"].as_table().unwrap().keys().map(String::as_str).collect();
    assert_eq!(own, ["base64", "miniz_oxide", "roxmltree", "shale-source-protocol"]);
    // the binary `shale-source-drawio` comes with the second half
    assert!(doc.get("bin").is_none());
    assert_eq!(doc["lib"]["name"].as_str(), Some("shale_addon_drawio"));
}

// spec: DIO-001
#[test]
fn dio_001_the_code_reads_no_file_opens_no_connection_and_starts_no_program() {
    let files = sources();
    assert!(files.len() >= 25, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let forbidden = [
        "std::fs",
        "fs::",
        "File::",
        "OpenOptions",
        "std::net",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "std::process",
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
            assert!(!text.contains(token), "{name} uses {token}: this crate takes bytes and gives values, and touches nothing outside the process");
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
