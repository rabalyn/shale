//! DEV-052: a test folder gets its name from `test_dir::TestDir`, not from the process ID.
//!
//! `cargo test --release` runs all unit tests as threads of one process, so
//! `temp_dir().join(format!("shale-…-{tag}-{}", std::process::id()))` is the same folder for two
//! tests with the same tag, and they remove and rewrite each other's files (#671, #657, #659).
//! This test finds every `process::id()` in `src/` and `tests/` and fails unless the line is in
//! `tests/pid_names_allowlist.txt`: one entry per line, `path | text of the line | reason`, for
//! production code that makes a unique name at run time and for test data that is not a path.
//! An entry that matches no line fails too, so the list does not grow stale.

use std::path::{Path, PathBuf};

const ALLOWLIST: &str = "tests/pid_names_allowlist.txt";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// `src/a/b.rs`: the path below the repository, always with `/`.
fn rel(root: &Path, file: &Path) -> String {
    let parts: Vec<_> = file.strip_prefix(root).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    parts.join("/")
}

struct Entry {
    file: String,
    text: String,
    used: bool,
}

fn allowlist(root: &Path) -> Vec<Entry> {
    let text = std::fs::read_to_string(root.join(ALLOWLIST)).unwrap();
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| {
            let parts: Vec<_> = l.splitn(3, " | ").map(str::trim).collect();
            assert!(parts.len() == 3 && parts.iter().all(|p| !p.is_empty()), "{ALLOWLIST}: `{l}` is not `path | text of the line | reason`");
            Entry { file: parts[0].to_string(), text: parts[1].to_string(), used: false }
        })
        .collect()
}

// spec: DEV-052
#[test]
fn dev_052_no_test_folder_is_named_after_the_process_id_alone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut entries = allowlist(root);
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("tests"), &mut files);
    files.sort();
    let me = rel(root, &root.join("tests/temp_dir_names.rs"));
    let mut found = Vec::new();
    for file in &files {
        let name = rel(root, file);
        if name == me {
            continue;
        }
        for (i, line) in std::fs::read_to_string(file).unwrap().lines().enumerate() {
            if !line.contains("process::id()") {
                continue;
            }
            let mut allowed = false;
            for e in entries.iter_mut().filter(|e| e.file == name && line.contains(&e.text)) {
                e.used = true;
                allowed = true;
            }
            if !allowed {
                found.push(format!("{name}:{}: {}", i + 1, line.trim()));
            }
        }
    }
    let stale: Vec<_> = entries.iter().filter(|e| !e.used).map(|e| format!("{} | {}", e.file, e.text)).collect();
    assert!(
        found.is_empty(),
        "DEV-052: use `test_dir::TestDir::new(tag)` for a test folder instead of a name with the process ID (or, for production code that makes a unique name or test data that is not a path, add the line to {ALLOWLIST} with a reason):\n{}",
        found.join("\n")
    );
    assert!(stale.is_empty(), "{ALLOWLIST} has entries that match no line any more:\n{}", stale.join("\n"));
}
