//! The add-on crates of the lines-of-code report (DEV-246): every `.rs` file below `crates/<name>/`, by the module tree of
//! the crate's roots, else by the name rule.

use super::{analyze, list_files, read, walk, Source, Stats};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Whether a folder or file name (without `.rs`) says "test code".
fn is_test_name(name: &str) -> bool {
    let word = |s: &str, digits: bool| s.chars().all(|c| c.is_ascii_lowercase() || c == '_' || (digits && c.is_ascii_digit()));
    let suffixed = (name.ends_with("_test") || name.ends_with("_tests")) && word(name, true);
    let prefixed = name.strip_prefix("test_").is_some_and(|rest| !rest.is_empty() && word(rest, false));
    matches!(name, "test" | "tests" | "testdata") || suffixed || prefixed
}

/// The name rule for a file that no module tree reaches: some folder, or the file's name, says test.
fn name_says_test(rel: &str) -> bool {
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        let name = if parts.peek().is_some() { Some(part) } else { part.strip_suffix(".rs") };
        if name.is_some_and(is_test_name) {
            return true;
        }
    }
    false
}

/// Whether a file of the history is test code: integration tests always, else the module trees (`kinds`: the whole-file flag
/// of every file they reach), else the name rule.
pub(super) fn is_test_path(kinds: &BTreeMap<String, bool>, rel: &str) -> bool {
    let integration = rel.starts_with("tests/") || (rel.starts_with("crates/") && rel.split('/').nth(2) == Some("tests"));
    integration || kinds.get(rel).copied().unwrap_or_else(|| name_says_test(rel))
}

/// The files that are a crate root below `base` (`crates/<name>`), those that exist.
fn crate_roots(root: &Path, base: &str) -> Vec<String> {
    let mut out: Vec<String> = ["src/lib.rs", "src/main.rs", "build.rs"].iter().map(|f| format!("{base}/{f}")).collect();
    for dir in [format!("{base}/src/bin"), format!("{base}/examples")] {
        let direct = |rel: &String| {
            let below = &rel[dir.len() + 1..];
            !below.contains('/') || (below.split('/').count() == 2 && below.ends_with("/main.rs"))
        };
        out.extend(list_files(root, &dir, "rs").into_iter().filter(direct));
    }
    out.retain(|rel| root.join(rel).is_file());
    out
}

/// The files of one crate: its module trees first, then what they do not reach.
fn one_crate(root: &Path, name: &str) -> Result<Vec<Source>, String> {
    let base = format!("crates/{name}");
    let mut files = Vec::new();
    for rel in crate_roots(root, &base) {
        walk(root, &rel, true, name, name, false, &mut files)?;
    }
    let reached: BTreeSet<String> = files.iter().map(|f| f.rel.clone()).collect();
    let tests = format!("{base}/tests/");
    for rel in list_files(root, &base, "rs") {
        if !reached.contains(&rel) {
            let test = rel.starts_with(&tests) || name_says_test(&rel);
            let counts = analyze(&read(root, &rel)?, test).0;
            files.push(Source { rel, feature: name.to_string(), module: name.to_string(), counts, test });
        }
    }
    Ok(files)
}

/// The files of all crates below `root`; a tree without `crates/` has none.
pub(super) fn crate_sources(root: &Path) -> Result<Vec<Source>, String> {
    let Ok(entries) = fs::read_dir(root.join("crates")) else { return Ok(Vec::new()) };
    let mut names: Vec<String> = entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        out.extend(one_crate(root, &name)?);
    }
    Ok(out)
}

/// One row per crate.
pub(super) fn scan_crates(root: &Path) -> Result<BTreeMap<String, Stats>, String> {
    let mut rows: BTreeMap<String, Stats> = BTreeMap::new();
    for f in crate_sources(root)? {
        rows.entry(f.feature).or_default().add(&Stats::of_file(f.counts));
    }
    Ok(rows)
}
