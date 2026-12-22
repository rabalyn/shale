//! EXT-250 (#1269, ADR-0077 decision 2): the boundary of the SDK. It depends on `shale-source-protocol`, `serde`, `serde_json`, `base64` and `sha2` only; its code names no
//! file, socket, process or environment (only the stdio the helper was started with, threads and clocks for the waits); the host never depends on it; and it
//! follows the version of Shale (`version.workspace = true`, so the guard of the one version, #1270, can list it). The checks read the manifests as text
//! (no `toml` crate: the SDK has no dependency but those) and the sources, in the style of `no_io_tests.rs` of the protocol crate.

use std::path::{Path, PathBuf};

/// The only crates the SDK may depend on (EXT-250).
const ALLOWED: [&str; 5] = ["base64", "serde", "serde_json", "sha2", "shale-source-protocol"];

/// The `std` modules that reach outside the process, and crates that do the same. `std::io` (stdio and the pipes), `std::thread`, `std::time` and
/// `std::sync` are what the loops need and are allowed.
const STD_FORBIDDEN: &[&str] = &["fs", "net", "process", "env", "os", "path", "ffi"];
const CRATES_FORBIDDEN: &[&str] = &["tokio", "async_std", "mio", "libc", "nix", "reqwest", "ureq", "curl"];
/// The macros that read a file or the environment when the crate is compiled.
const MACROS_FORBIDDEN: &[&str] = &["include_str!", "include_bytes!", "include!", "env!", "option_env!"];

/// The code of a source file: its lines before the first `#[cfg(test)]`, without comment lines.
fn code(text: &str) -> String {
    text.lines().take_while(|l| l.trim() != "#[cfg(test)]").filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

fn word(s: &str) -> String {
    s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

/// The first segment of every path that follows `std::` (`std::fs::File` is `fs`, `std::{io, fs}` is `io` and `fs`).
fn std_modules(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(at) = rest.find("std::") {
        let after_word = rest[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
        rest = &rest[at + "std::".len()..];
        if after_word {
            continue;
        }
        if let Some(group) = rest.strip_prefix('{') {
            // the first word of each item of the group, items split at commas of the first level
            let mut depth = 1;
            let mut at_start = true;
            let mut current = String::new();
            for c in group.chars() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    ',' if depth == 1 => {
                        out.push(std::mem::take(&mut current));
                        at_start = true;
                    }
                    c if depth == 1 && at_start && (c.is_alphanumeric() || c == '_') => current.push(c),
                    _ => {
                        if depth == 1 && at_start && !current.is_empty() {
                            out.push(std::mem::take(&mut current));
                            at_start = false;
                        }
                    }
                }
            }
            out.push(current);
        } else {
            out.push(word(rest));
        }
    }
    out.retain(|m| !m.is_empty());
    out
}

/// What the code names that reaches outside the process.
fn io_uses(code: &str) -> Vec<String> {
    let mut found: Vec<String> = std_modules(code).into_iter().filter(|m| STD_FORBIDDEN.contains(&m.as_str())).map(|m| format!("std::{m}")).collect();
    for c in CRATES_FORBIDDEN {
        if code.contains(&format!("{c}::")) || code.contains(&format!("use {c};")) {
            found.push((*c).to_string());
        }
    }
    for m in MACROS_FORBIDDEN {
        let at_word_start = |i: usize| code[..i].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        if code.match_indices(m).any(|(i, _)| at_word_start(i)) {
            found.push((*m).to_string());
        }
    }
    found.sort();
    found.dedup();
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("a folder of the sources").flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The names in the dependency tables of a manifest (`[dependencies]`, `[dev-dependencies]`, `[build-dependencies]` and the same under `[target.*]`),
/// with the table they are in. A line `name = ...` or `name.workspace = true` is a dependency; so is the table `[dependencies.name]`.
fn dependencies(manifest: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // the kind of the dependency table the reader is in (`dependencies`, `dev-dependencies`, ...)
    let mut current: Option<String> = None;
    for line in manifest.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = None;
            let parts: Vec<&str> = header.split('.').map(str::trim).collect();
            if let Some(i) = parts.iter().position(|p| p.ends_with("dependencies")) {
                match parts.get(i + 1) {
                    Some(name) => out.push((parts[i].to_string(), name.trim_matches('"').to_string())),
                    None => current = Some(parts[i].to_string()),
                }
            }
        } else if let Some(kind) = &current {
            if let Some((name, _)) = line.split_once('=').filter(|_| !line.starts_with('#')) {
                out.push((kind.clone(), name.trim().split('.').next().unwrap_or_default().trim_matches('"').to_string()));
            }
        }
    }
    out
}

fn sdk_manifest() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).expect("the manifest of the SDK")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

// spec: EXT-250
#[test]
fn ext_250_the_scanner_finds_files_sockets_processes_environment_and_file_macros() {
    let fixture = "use std::io::{Read, Write};\nuse std::{fs, net::TcpStream};\nlet c = std::process::Command::new(\"x\");\nlet v = std::env::var(\"A\");\nuse tokio::net;\nlet t = include_str!(\"x\");\nlet n = env!(\"CARGO_PKG_NAME\");\n// std::fs::read in a comment\nuse std::sync::mpsc;\nuse mystd::fs;\n#[cfg(test)]\nmod tests { use std::os; }\n";
    assert_eq!(io_uses(&code(fixture)), ["env!", "include_str!", "std::env", "std::fs", "std::net", "std::process", "tokio"]);
    let allowed = "use std::io::{BufRead, BufReader, Read, Write};\nuse std::sync::mpsc;\nuse std::thread;\nuse std::time::Duration;\nstd::thread::sleep(d);\nuse std::collections::HashMap;\nlet x = my_env!(1);\n";
    assert!(io_uses(&code(allowed)).is_empty(), "{:?}", io_uses(&code(allowed)));
}

// spec: EXT-250
#[test]
fn ext_250_the_dependency_reader_sees_every_table_and_form() {
    let fixture = "[package]\nname = \"x\"\n\n[dependencies]\nserde = { version = \"1\" }\nserde_json = \"1\"\nlocal.workspace = true\n\n[dev-dependencies]\ntoml = \"1\"\n\n[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n\n[build-dependencies.cc]\nversion = \"1\"\n";
    let found: Vec<String> = dependencies(fixture).into_iter().map(|(_, n)| n).collect();
    assert_eq!(found, ["serde", "serde_json", "local", "toml", "libc", "cc"]);
}

// spec: EXT-250
#[test]
fn ext_250_the_sdk_depends_on_the_protocol_and_its_named_crates_only() {
    let manifest = sdk_manifest();
    let deps = dependencies(&manifest);
    let mut names: Vec<&str> = deps.iter().map(|(_, n)| n.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ALLOWED, "the dependency list of the SDK (EXT-250): {deps:?}");
    assert!(deps.iter().all(|(kind, _)| kind == "dependencies"), "no dev, build or target dependency: {deps:?}");
}

// spec: EXT-250
#[test]
fn ext_250_the_sdk_follows_the_version_of_shale_and_is_never_published() {
    let manifest = sdk_manifest();
    let lines: Vec<&str> = manifest.lines().map(str::trim).collect();
    assert!(lines.contains(&"version.workspace = true"), "the SDK's version follows Shale's (ADR-0077 decision 6; it must be in the list of the one-version guard)");
    assert!(lines.contains(&"publish = false"));
}

// spec: EXT-250
#[test]
fn ext_250_the_sdk_does_no_file_network_process_or_environment_io() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() >= 8, "the sources were found");
    let own_tests = ["boundary_tests.rs", "example.rs", "long_tests.rs", "serve_tests.rs"];
    let mut found = Vec::new();
    for p in files.iter().filter(|p| !own_tests.iter().any(|t| p.file_name().is_some_and(|n| n == *t))) {
        for u in io_uses(&code(&std::fs::read_to_string(p).expect("a source file"))) {
            found.push(format!("{}: {u}", p.strip_prefix(&src).expect("below src").display()));
        }
    }
    assert!(found.is_empty(), "the SDK names I/O beyond stdio (EXT-250):\n{}", found.join("\n"));
}

// spec: EXT-250
#[test]
fn ext_250_the_host_never_depends_on_the_sdk() {
    let root = repo_root();
    let mut manifests = vec![root.join("Cargo.toml"), root.join("crates").join("shale-source-protocol").join("Cargo.toml")];
    manifests.extend(std::fs::read_dir(root.join("crates")).expect("the crates").flatten().map(|e| e.path().join("Cargo.toml")).filter(|p| p.is_file()));
    // the host is the root crate and every crate that is not an add-on and not the SDK itself
    for m in manifests {
        let text = std::fs::read_to_string(&m).expect("a manifest");
        let is_addon = text.lines().any(|l| l.trim().starts_with("name = \"shale-addon-") && !l.contains("shale-addon-sdk"));
        let is_sdk = text.lines().any(|l| l.trim() == "name = \"shale-addon-sdk\"");
        if !is_addon && !is_sdk {
            assert!(dependencies(&text).iter().all(|(_, n)| n != "shale-addon-sdk"), "{} depends on the add-on SDK: the host never does (EXT-250)", m.display());
        }
    }
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    assert!(files.len() > 50, "the host's sources were found");
    let users: Vec<String> = files.iter().filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("use shale_addon_sdk") || t.contains("shale_addon_sdk::"))).map(|p| p.display().to_string()).collect();
    assert!(users.is_empty(), "the host's sources name the SDK (EXT-250): {users:?}");
}
