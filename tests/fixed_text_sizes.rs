//! No fixed text sizes in the interface (CFG-100, #1772). Text of the interface takes its size from
//! the text styles of `src/theme.rs` or from the named sizes there, so that the font setting and the
//! interface size reach all of it. This test counts, in the production code of `src/` and
//! `crates/*/src`, the places that give text a size as a number: `.size(12.0)`,
//! `FontId::proportional(12.0)` (also `monospace` and `new`), `fonts::font(12.0)`, each also with
//! `fonts::px(12.0)` in place of the number. `.size(..)` on a spinner is the size of a picture and
//! not counted. Files that may have such places are in `tests/fixed_text_sizes.txt` with their
//! count and the reason: the test fails for a new place, and for a count that is no longer true.

mod rs_scan;

use rs_scan::{functions, production_sources, top_level_modules, Source};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const LIST: &str = "tests/fixed_text_sizes.txt";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Whether `rest`, the code after an opening parenthesis, starts with a number of its own,
/// possibly inside `fonts::px(..)`.
fn starts_with_number(rest: &str) -> bool {
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("crate::").unwrap_or(rest);
    let rest = rest.strip_prefix("fonts::px(").map_or(rest, str::trim_start);
    rest.starts_with(|c: char| c.is_ascii_digit())
}

/// The lines of the fixed text sizes in `code` (comments and strings blanked), counted from 1.
fn fixed_sizes(code: &str) -> Vec<usize> {
    const CALLS: [&str; 5] = [".size(", "FontId::proportional(", "FontId::monospace(", "FontId::new(", "fonts::font("];
    let mut lines = Vec::new();
    for call in CALLS {
        for (at, _) in code.match_indices(call) {
            let line_start = code[..at].rfind('\n').map_or(0, |i| i + 1);
            if call == ".size(" && code[line_start..at].contains("Spinner") {
                continue;
            }
            if starts_with_number(&code[at + call.len()..]) {
                lines.push(code[..at].matches('\n').count() + 1);
            }
        }
    }
    lines.sort_unstable();
    lines
}

/// The production sources of `src/` and of the crates below `crates/`.
fn sources(root: &Path) -> Vec<Source> {
    let mut dirs = vec!["src".to_string()];
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        if root.join("crates").join(&name).join("src").is_dir() {
            dirs.push(format!("crates/{name}/src"));
        }
    }
    dirs.iter().flat_map(|d| production_sources(root, d)).collect()
}

/// The count of each file that has any, and where: the function and the line.
fn found(sources: &[Source]) -> BTreeMap<String, (usize, String)> {
    sources
        .iter()
        .filter_map(|s| {
            let lines = fixed_sizes(&s.code);
            let funcs = functions(&s.code);
            let at = |line: usize| funcs.iter().filter(|f| f.line <= line && f.code_lines > 0).max_by_key(|f| f.line).map_or_else(|| "-".to_string(), |f| format!("fn {}{}", f.name, f.signature));
            let places: Vec<String> = lines.iter().map(|&l| format!("{l} ({})", at(l))).collect();
            (!lines.is_empty()).then(|| (s.rel.clone(), (lines.len(), places.join(", "))))
        })
        .collect()
}

/// `file | count | reason`, comment lines with `#`.
fn listed() -> BTreeMap<String, usize> {
    let text = fs::read_to_string(root().join(LIST)).unwrap();
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| match l.split('|').map(str::trim).collect::<Vec<_>>().as_slice() {
            [file, count, reason] if !reason.is_empty() => (file.to_string(), count.parse().unwrap()),
            _ => panic!("{LIST}: a line is `file | count | reason`: `{l}`"),
        })
        .collect()
}

fn differences(found: &BTreeMap<String, (usize, String)>, listed: &BTreeMap<String, usize>) -> Vec<String> {
    let files: std::collections::BTreeSet<&String> = found.keys().chain(listed.keys()).collect();
    files
        .into_iter()
        .filter_map(|f| {
            let (now, places) = found.get(f).map_or((0, ""), |(n, p)| (*n, p.as_str()));
            let may = listed.get(f).copied().unwrap_or(0);
            match now.cmp(&may) {
                std::cmp::Ordering::Greater => Some(format!("{f}: {now} fixed text sizes, {may} allowed, at line {places}. Use a text style or a size of src/theme.rs (CFG-100).")),
                std::cmp::Ordering::Less => Some(format!("{f}: {now} fixed text sizes, {may} listed. Lower or delete its line in {LIST}.")),
                std::cmp::Ordering::Equal => None,
            }
        })
        .collect()
}

/// spec: CFG-100
#[test]
fn cfg_100_the_interface_has_no_new_fixed_text_size() {
    let sources = sources(&root());
    for module in top_level_modules(&root()) {
        let (file, dir) = (format!("src/{module}.rs"), format!("src/{module}/"));
        assert!(sources.iter().any(|s| s.rel == file || s.rel.starts_with(&dir)), "the scan read nothing of the module {module}");
    }
    let problems = differences(&found(&sources), &listed());
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// spec: CFG-100
#[test]
fn cfg_100_a_new_fixed_size_is_found() {
    let new = "RichText::new(a).size(12.0); x.size(crate::fonts::px(11.0)); FontId::proportional(13.0); fonts::font(9.0);";
    assert_eq!(fixed_sizes(new).len(), 4);
    let fine = "x.size(theme::title_size()).size(base * 0.9); Spinner::new().size(14.0);\nFontId::new(size, f); ui.size(); crate::fonts::px(22.0);";
    assert_eq!(fixed_sizes(fine), Vec::<usize>::new());
    let one = BTreeMap::from([("src/new.rs".to_string(), (1, "1 (show)".to_string()))]);
    assert_eq!(differences(&one, &BTreeMap::new()).len(), 1);
}
