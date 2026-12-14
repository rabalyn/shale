//! DEV-171 (DEV-130): a test does not assert that something was fast.
//!
//! A test that bounds `elapsed()` (or a `took` made from it) from above by a few seconds or
//! milliseconds fails on a busy machine, in the instrumented coverage run, in `cargo test --release`
//! (the tests as threads of one process) and on the CI runners (#1167, #1168, #1170). A test counts
//! work instead, or waits for a condition and bounds the wait only as a hang guard (10 seconds or
//! more, `poll_until`: 120 s). This test finds every assertion in test code that bounds an elapsed
//! time from above by less than 10 seconds and fails unless the line is in
//! `tests/timing_allowlist.txt`: one entry per line, `path | text of the line | reason`. An entry
//! that matches no line fails too, so the list does not grow stale. Lower bounds (a test that
//! checks that something waited) cannot fail from load and are not looked at.
//!
//! Test code is: a file named `*_tests.rs` or `tests.rs`, a file below a `tests` folder, and the
//! `mod` that follows a `#[cfg(test)]` line to the end of its file.

use std::path::{Path, PathBuf};

const ALLOWLIST: &str = "tests/timing_allowlist.txt";

/// The shortest upper bound, in seconds, that counts as a guard against a hang.
const GUARD_SECS: u64 = 10;

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !matches!(path.file_name().and_then(|n| n.to_str()), Some("target" | "vendor" | ".git")) {
                rust_files(&path, out);
            }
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

fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.ends_with("_tests.rs") || name == "tests.rs" || format!("/{rel}").contains("/tests/")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The number that `text` starts with.
fn number(text: &str) -> Option<u64> {
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Whether the line has `elapsed()`, `took` or `slowest` (optionally with `.as_secs()` and the like) compared with `<` or `<=`.
fn bounds_elapsed_from_above(line: &str) -> bool {
    ["elapsed()", "took", "slowest"].iter().any(|marker| {
        line.match_indices(marker).any(|(at, _)| {
            let end = at + marker.len();
            if *marker != "elapsed()" {
                let before = line[..at].chars().next_back();
                let after = line[end..].chars().next();
                if before.is_some_and(is_word_char) || after.is_some_and(is_word_char) {
                    return false;
                }
            }
            let mut rest = &line[end..];
            if rest.starts_with(".as_") {
                let Some(close) = rest.find(')') else { return false };
                rest = &rest[close + 1..];
            }
            rest.trim_start().starts_with('<')
        })
    })
}

/// Whether the bound of the line is a guard against a hang: `from_secs(n)` or `as_secs() < n` with n of 10 or more.
fn is_hang_guard(line: &str) -> bool {
    if line.contains("from_millis") || line.contains("from_micros") {
        return false;
    }
    let from_secs = line.match_indices("from_secs(").any(|(at, m)| number(&line[at + m.len()..]).is_some_and(|n| n >= GUARD_SECS));
    let as_secs = line.match_indices("as_secs()").any(|(at, m)| {
        let rest = line[at + m.len()..].trim_start();
        rest.starts_with('<') && number(rest.trim_start_matches(['<', '=', ' '])).is_some_and(|n| n >= GUARD_SECS)
    });
    from_secs || as_secs
}

/// Whether an assertion on this line bounds an elapsed time from above by less than a guard.
fn asserts_speed(line: &str) -> bool {
    line.contains("assert") && bounds_elapsed_from_above(line) && !is_hang_guard(line)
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

/// The offending lines of one file as `(line number, trimmed line)`.
fn offenders(source: &str, whole_file: bool) -> Vec<(usize, String)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut inline = false;
    let mut found = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if line.trim() == "#[cfg(test)]" && lines.get(i + 1).is_some_and(|next| next.trim_start().starts_with("mod ") || next.trim_start().starts_with("pub mod ") || next.trim_start().starts_with("pub(crate) mod ")) {
            inline = true;
        }
        if (whole_file || inline) && asserts_speed(line) {
            found.push((i + 1, line.trim().to_string()));
        }
    }
    found
}

// spec: DEV-171, DEV-130
#[test]
fn dev_171_no_test_asserts_that_something_was_fast() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut entries = allowlist(root);
    let mut files = Vec::new();
    for top in ["src", "crates", "tests"] {
        rust_files(&root.join(top), &mut files);
    }
    files.sort();
    let me = "tests/test_timing.rs";
    let mut found = Vec::new();
    for file in &files {
        let name = rel(root, file);
        if name == me {
            continue;
        }
        for (n, line) in offenders(&std::fs::read_to_string(file).unwrap(), is_test_file(&name)) {
            let mut allowed = false;
            for e in entries.iter_mut().filter(|e| e.file == name && line.contains(&e.text)) {
                e.used = true;
                allowed = true;
            }
            if !allowed {
                found.push(format!("{name}:{n}: {line}"));
            }
        }
    }
    let stale: Vec<_> = entries.iter().filter(|e| !e.used).map(|e| format!("{} | {}", e.file, e.text)).collect();
    assert!(
        found.is_empty(),
        "DEV-171: a test counts work (calls, blocks, bytes, frames) or waits for a condition; a time bound is only a guard against a hang of {GUARD_SECS} seconds or more (or, for a genuine case, a line of {ALLOWLIST} with its reason):\n{}",
        found.join("\n")
    );
    assert!(stale.is_empty(), "{ALLOWLIST} has entries that match no line any more:\n{}", stale.join("\n"));
}

// spec: DEV-171
#[test]
fn dev_171_the_check_tells_a_speed_assertion_from_a_hang_guard() {
    for fast in [
        "assert!(t.elapsed() < Duration::from_secs(5));",
        "assert!(started.elapsed() < Duration::from_millis(250), \"{:?}\", started.elapsed());",
        "assert!(took < std::time::Duration::from_secs(2), \"took {took:?}\");",
        "assert!(start.elapsed().as_secs() < 3);",
        "assert!(slowest <= Duration::from_millis(500));",
        "prop_assert!(started.elapsed() < Duration::from_secs(9));",
    ] {
        assert!(asserts_speed(fast), "{fast}");
    }
    for fine in [
        "assert!(t.elapsed() < Duration::from_secs(60), \"the job ends\");",
        "assert!(start.elapsed().as_secs() < 30);",
        "assert!(t.elapsed() >= Duration::from_millis(150));",
        "assert!(took >= Duration::from_millis(1200));",
        "while t.elapsed() < Duration::from_secs(1) {",
        "assert!(mistook < Duration::from_secs(1));",
        "assert_eq!(took_part, 3);",
    ] {
        assert!(!asserts_speed(fine), "{fine}");
    }
    let source = "fn real() {\n    assert!(t.elapsed() < Duration::from_secs(1));\n}\n#[cfg(test)]\nmod tests {\n    fn t() {\n        assert!(t.elapsed() < Duration::from_secs(1));\n    }\n}\n";
    assert_eq!(offenders(source, false), [(7, "assert!(t.elapsed() < Duration::from_secs(1));".to_string())], "only the test module of a source file");
    assert_eq!(offenders(source, true).len(), 2, "all of a test file");
    assert!(is_test_file("src/a/b_tests.rs") && is_test_file("src/a/tests.rs") && is_test_file("tests/x.rs") && !is_test_file("src/a/b.rs"));
}
