//! SEC-066: curl never follows a redirect itself. The redirect core (`http_redirect::follow`) reads each `Location`,
//! pins the next host to a public address and allows https only; a curl that follows on its own (`-L`, `--location`)
//! would go around all of that.
//!
//! This test finds every start of curl (`program::confined("curl", …)`, `unconfined("curl", …)` or `sandbox::curl::confined_curl(…)`, which starts curl through the connection broker) in `src/` and
//! `crates/`, outside test code, and fails unless its arguments (the next lines) hold `--max-redirs 0` and neither `-L`
//! nor `--location`. A start may take the options of its transfers from a function of [`BUILDERS`] instead, whose own body
//! must hold them. Other programs that take a `-L` (`ssh-add -L`) start no curl and are not looked at.

use std::path::{Path, PathBuf};

/// How many lines after the start of curl its arguments are looked for in.
const WINDOW: usize = 12;

/// The functions that write the options of a transfer: a start of curl that calls one has `--max-redirs 0` from it, and the
/// body of the function must hold this text and no `-L` ([`builder_fault`]).
const BUILDERS: &[(&str, &str, &str)] = &[
    ("src/http_curl.rs", "transfer_args", "\"--max-redirs\", \"0\""),
    // one file of a run for many (SYNC-250): it writes the options of `transfer_args` for each of them
    ("src/http_curl/file.rs", "push_member", "transfer_args("),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target" || n == "tests") {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// A file (path below the repository) that is test code as a whole: `foo_tests.rs`, `tests.rs`, and any file in a folder
/// like that (`xwiki_env_tests/`).
fn is_test_file(relative: &Path) -> bool {
    let test_name = |n: &str| n == "tests" || n.ends_with("_tests");
    relative.with_extension("").components().any(|c| test_name(&c.as_os_str().to_string_lossy()))
}

/// The lines of a file before its `#[cfg(test)] mod …` (at the left edge); a single test item before it stays.
fn production_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let end = (0..lines.len()).find(|&i| lines[i].starts_with("#[cfg(test)]") && lines.get(i + 1).is_some_and(|n| n.starts_with("mod ") || n.starts_with("pub mod ") || n.starts_with("pub(crate) mod "))).unwrap_or(lines.len());
    lines[..end].to_vec()
}

fn starts_curl(line: &str) -> bool {
    // `confined_curl(` is the start of the broker (SEC-071) that the callers use; its own definition and the doc of it are not a start
    line.contains("confined(\"curl\"") || (line.contains("confined_curl(") && !line.contains("fn confined_curl") && !line.trim_start().starts_with("//"))
}

/// Why the function `name` of `text` does not give `needs` to every run of curl it writes options for.
fn builder_fault(text: &str, name: &str, needs: &str) -> Option<String> {
    let lines = production_lines(text);
    let Some(start) = lines.iter().position(|l| l.starts_with(&format!("fn {name}("))) else { return Some(format!("there is no function `{name}`")) };
    let body: Vec<&str> = lines[start + 1..].iter().take_while(|l| **l != "}").copied().filter(|l| !l.trim_start().starts_with("//")).collect();
    let body = body.join("\n");
    if body.contains("\"-L\"") || body.contains("--location") {
        return Some(format!("`{name}` writes -L or --location"));
    }
    (!body.contains(needs)).then(|| format!("`{name}` does not hold {needs}"))
}

/// What is wrong with the curl starts in `lines`, as `line: why`; and how many starts there are.
fn check(lines: &[&str]) -> (Vec<String>, usize) {
    let mut wrong = Vec::new();
    let mut starts = 0;
    for (i, line) in lines.iter().enumerate() {
        if !starts_curl(line) {
            continue;
        }
        starts += 1;
        let window = lines[i..lines.len().min(i + WINDOW)].join("\n");
        if window.contains("\"-L\"") || window.contains("--location") {
            wrong.push(format!("{}: curl is started with -L or --location", i + 1));
        }
        let from_builder = BUILDERS.iter().any(|(_, name, _)| window.contains(&format!("{name}(")));
        if !window.contains("\"--max-redirs\", \"0\"") && !from_builder {
            wrong.push(format!("{}: curl is started without --max-redirs 0", i + 1));
        }
    }
    (wrong, starts)
}

// spec: SEC-066
#[test]
fn sec_066_no_curl_start_follows_redirects_and_every_one_says_max_redirs_0() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("crates"), &mut files);
    files.sort();
    let (mut found, mut starts) = (Vec::new(), 0);
    for file in &files {
        let relative = file.strip_prefix(root).unwrap();
        if is_test_file(relative) {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        let (wrong, n) = check(&production_lines(&text));
        starts += n;
        let name: Vec<_> = relative.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        found.extend(wrong.into_iter().map(|w| format!("{}:{w}", name.join("/"))));
    }
    for (file, name, needs) in BUILDERS {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        found.extend(builder_fault(&text, name, needs).map(|why| format!("{file}: {why}")));
    }
    assert!(starts >= 3, "the test found only {starts} starts of curl: it looks for the wrong text");
    assert!(found.is_empty(), "curl must follow no redirect itself (SEC-066):\n{}", found.join("\n"));
}

// spec: SEC-066
#[test]
fn sec_066_the_check_finds_a_curl_that_follows_and_one_without_max_redirs() {
    let (wrong, starts) = check(&["let mut c = program::confined(\"curl\", &p);", "c.args([\"-q\", \"-L\", \"--max-redirs\", \"5\"]);"]);
    assert_eq!((wrong.len(), starts), (2, 1), "{wrong:?}");
    let (wrong, _) = check(&["let mut c = program::confined(\"curl\", &p);", "c.args([\"-q\", \"--location\"]);"]);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    let (wrong, starts) = check(&["let mut c = program::confined(\"curl\", &p);", "c.args([\"-q\", \"--max-redirs\", \"0\"]);", "c.arg(\"-L\");"]);
    assert_eq!((wrong.len(), starts), (1, 1), "a -L inside the window is still found: {wrong:?}");
    let (wrong, starts) = check(&["c.arg(\"-L\"); // ssh-add -L, no curl"]);
    assert_eq!((wrong.len(), starts), (0, 0));
    let (wrong, starts) = check(&["let mut c = confined_curl(&f);", "c.args(transfer_args(url));"]);
    assert_eq!((wrong.len(), starts), (0, 1), "the options come from a function that is checked itself: {wrong:?}");
    let needs = "\"--max-redirs\", \"0\"";
    let body = |line: &str| format!("fn transfer_args(url: &str) {{\n    {line}\n}}\nfn other() {{\n    c.args([\"--max-redirs\", \"0\"]);\n}}\n");
    assert_eq!(builder_fault(&body("c.args([\"--max-redirs\", \"0\"]);"), "transfer_args", needs), None);
    for line in ["c.args([\"-g\"]);", "// \"--max-redirs\", \"0\"", "c.args([\"--max-redirs\", \"0\", \"-L\"]);"] {
        assert!(builder_fault(&body(line), "transfer_args", needs).is_some(), "{line}");
    }
    assert!(builder_fault("", "transfer_args", needs).is_some(), "a function that is gone is noticed");
}
