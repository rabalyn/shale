//! EXT-076 (#1044, ADR-0056 decision d): the protocol crate does no I/O. Its code (the part of a
//! file before its `#[cfg(test)]` tests) names no file, socket, process, environment or thread:
//! it reads and writes through the `Read` and `Write` traits it is given and nothing else, so a
//! helper that links it gains no power from it. Its `Cargo.toml` dependencies are checked by the
//! per-add-on crate guard (#1045).

use std::path::{Path, PathBuf};

/// The `std` modules that reach outside the process, and crates that do the same.
const STD_FORBIDDEN: &[&str] = &["fs", "net", "process", "env", "thread", "os"];
const CRATES_FORBIDDEN: &[&str] = &["tokio", "async_std", "mio", "libc", "nix", "reqwest", "ureq", "curl"];

/// The code of a source file: its lines before the first `#[cfg(test)]`, without comment lines.
fn code(text: &str) -> String {
    text.lines().take_while(|l| l.trim() != "#[cfg(test)]").filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

fn word(s: &str) -> String {
    s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

/// The first segment of every path that follows `std::` (`std::fs::File` is `fs`, `std::{io, fs}`
/// is `io` and `fs`).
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
            let mut start = true;
            let mut i = 0;
            let chars: Vec<char> = group.chars().collect();
            while i < chars.len() && depth > 0 {
                match chars[i] {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    ',' if depth == 1 => start = true,
                    c if start && depth == 1 && (c.is_alphanumeric() || c == '_') => {
                        out.push(word(&group[group.char_indices().nth(i).unwrap().0..]));
                        start = false;
                    }
                    _ => {}
                }
                i += 1;
            }
        } else {
            out.push(word(rest));
        }
    }
    out.retain(|m| !m.is_empty());
    out
}

/// What the code names that does I/O.
fn io_uses(code: &str) -> Vec<String> {
    let mut found: Vec<String> = std_modules(code).into_iter().filter(|m| STD_FORBIDDEN.contains(&m.as_str())).map(|m| format!("std::{m}")).collect();
    for c in CRATES_FORBIDDEN {
        if code.contains(&format!("{c}::")) || code.contains(&format!("use {c};")) {
            found.push((*c).to_string());
        }
    }
    found.sort();
    found.dedup();
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

// spec: EXT-076
#[test]
fn ext_076_the_scanner_finds_files_sockets_processes_environment_and_threads() {
    let fixture = "use std::io::{Read, Write};\nuse std::{fs, net::TcpStream};\nlet t = std::thread::spawn(f);\nlet c = std::process::Command::new(\"x\");\nlet v = std::env::var(\"A\");\nuse tokio::net;\n// std::fs::read in a comment\nuse std::sync::mpsc;\nuse mystd::fs;\n#[cfg(test)]\nmod tests { use std::os; }\n";
    assert_eq!(io_uses(&code(fixture)), ["std::env", "std::fs", "std::net", "std::process", "std::thread", "tokio"]);
    assert!(io_uses(&code("use std::io::{BufRead, Write};\nuse std::sync::mpsc;\nuse std::collections::HashMap;\n")).is_empty(), "the Read and Write traits and channels are not I/O");
}

// spec: EXT-076, EXT-190, EXT-253
#[test]
fn ext_076_the_protocol_crate_and_the_helper_crates_do_no_io() {
    // the protocol crate and the pure domain helper crates of EXT-253, which hold the code that used to be in this crate
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let mut found = Vec::new();
    for name in ["shale-source-protocol", "shale-tzrule", "shale-ical", "shale-dav", "shale-people"] {
        let src = crates.join(name).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        assert!(!files.is_empty(), "the sources of {name} were found");
        if name == "shale-source-protocol" {
            assert!(files.len() > 5, "the sources were found");
        }
        for p in files {
            if p.file_name().is_some_and(|n| n == "no_io_tests.rs") {
                continue;
            }
            for u in io_uses(&code(&std::fs::read_to_string(&p).unwrap())) {
                found.push(format!("{name}/{}: {u}", p.strip_prefix(&src).unwrap().display()));
            }
        }
    }
    assert!(found.is_empty(), "the protocol crate or a helper crate names I/O (EXT-076):\n{}", found.join("\n"));
}
