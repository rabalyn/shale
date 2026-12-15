//! The text scan that `tests/layers.rs` (DEV-124) and `tests/fn_length.rs` (DEV-125) share: the
//! production code of `src/` with comments and strings blanked and test code cut out, and the
//! functions of such a text. No `syn`: a small scanner, so the two tests need only `std`.
//!
//! What it does not see (the tests repeat the parts that matter to them):
//! - macro bodies are text like any other; a path made by `concat!` or `paste!` is not seen;
//! - test code is cut only as `#[cfg(test)]` and `#[cfg(all(test, ...))]` items, `#![cfg(test)]`
//!   files, and the files such an item declares (`mod x;`, also with `#[path]`); `any(test, ...)`
//!   and `not(test)` are production code;
//! - a test item is cut where it ends, not at the first one of a file: the code after a test helper,
//!   a test-only field or a `use` is looked at (`cut::cut_tests` can keep strings and comments for the
//!   rules that read them; [`clean`] blanks them);
//! - an item with a `#[cfg(test)]` attribute ends at its first top-level `{...}`, `;` or `,`, or
//!   where the block it stands in ends (a struct field, a call argument).

mod cut;

use cut::{cut_tests, is_ident, is_test_attr, matching, strip};
use std::fs;
use std::path::{Path, PathBuf};

/// A production file of `src/`: its path relative to the crate root (always with `/`) and its
/// text, with comments and string contents blanked (a string is `"sss"`, a comment is spaces) and
/// every test item cut out. A character keeps its line, so a line number is the real one.
pub struct Source {
    pub rel: String,
    pub code: String,
}

/// A function found in cleaned text.
pub struct Func {
    pub name: String,
    /// The line of the `fn` keyword, counted from 1.
    pub line: usize,
    /// The lines from the `fn` keyword to the closing brace that are not blank (comments are
    /// blank in cleaned text): the measure of clippy's `too-many-lines-threshold`.
    pub code_lines: usize,
    /// The text between the name and the opening brace of the body, without white space.
    pub signature: String,
}

/// The outer attributes right before the item at `item` (`#[...]`), as `(start, end)` of each,
/// nearest first, in stripped text.
fn attrs_before(c: &[char], item: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut k = item;
    loop {
        while k > 0 && c[k - 1].is_whitespace() {
            k -= 1;
        }
        if k == 0 || c[k - 1] != ']' {
            return out;
        }
        let end = k - 1;
        let mut depth = 0;
        let mut j = end;
        loop {
            if c[j] == ']' {
                depth += 1;
            } else if c[j] == '[' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            if j == 0 {
                return out;
            }
            j -= 1;
        }
        if j == 0 || c[j - 1] != '#' {
            return out;
        }
        out.push((j - 1, end));
        k = j - 1;
    }
}

/// Comments, strings and test items gone: what the scans read.
pub fn clean(src: &str) -> String {
    cut_tests(src, true)
}

/// A `mod name;` of a file: its name, the string of a `#[path = "..."]` on it, and whether a
/// test-only attribute is on it.
struct ModDecl {
    name: String,
    path: Option<String>,
    test: bool,
}

/// Every `mod name;` of a file; `raw` is the text before stripping (for the string of `#[path]`).
fn mod_decls(raw: &str, stripped: &str) -> Vec<ModDecl> {
    let c: Vec<char> = stripped.chars().collect();
    let r: Vec<char> = raw.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < c.len() {
        let word = c[i] == 'm' && c[i + 1] == 'o' && c[i + 2] == 'd' && c[i + 3].is_whitespace() && (i == 0 || !is_ident(c[i - 1]));
        if !word {
            i += 1;
            continue;
        }
        let mut k = i + 3;
        while k < c.len() && c[k].is_whitespace() {
            k += 1;
        }
        let start = k;
        while k < c.len() && is_ident(c[k]) {
            k += 1;
        }
        let name: String = c[start..k].iter().collect();
        while k < c.len() && c[k].is_whitespace() {
            k += 1;
        }
        if name.is_empty() || c.get(k) != Some(&';') {
            i += 3;
            continue;
        }
        // the visibility before `mod` is no attribute: step over `pub` or `pub(...)`
        let mut item = i;
        while item > 0 && c[item - 1].is_whitespace() {
            item -= 1;
        }
        if item > 0 && c[item - 1] == ')' {
            let mut j = item - 1;
            while j > 0 && c[j] != '(' {
                j -= 1;
            }
            item = j;
        }
        if item >= 3 && c[item - 3..item].iter().collect::<String>() == "pub" {
            item -= 3;
        }
        let mut decl = ModDecl { name, path: None, test: false };
        for (a, b) in attrs_before(&c, item) {
            let attr: String = c[a..=b].iter().collect();
            decl.test |= is_test_attr(&attr);
            if attr.replace(' ', "").starts_with("#[path=") {
                let raw_attr: String = r[a..=b].iter().collect();
                decl.path = raw_attr.split('"').nth(1).map(str::to_string);
            }
        }
        out.push(decl);
        i = k;
    }
    out
}

/// The top-level modules of the crate that exist in a normal build: the `mod x;` of `src/main.rs`
/// that carry no test-only attribute, sorted.
pub fn top_level_modules(root: &Path) -> Vec<String> {
    let raw = fs::read_to_string(root.join("src/main.rs")).expect("src/main.rs");
    let mut v: Vec<String> = mod_decls(&raw, &strip(&raw)).into_iter().filter(|d| !d.test).map(|d| d.name).collect();
    v.sort();
    v
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "testdata") {
                continue;
            }
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn rel_string(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// The files that are test code: those a `#[cfg(test)] mod x;` declares (also with `#[path]`),
/// everything a test file declares, everything in the folder of a test module.
fn test_files(files: &[(String, String)]) -> Vec<String> {
    let rels: Vec<&str> = files.iter().map(|(r, _)| r.as_str()).collect();
    let decls: Vec<(&str, Vec<ModDecl>)> = files.iter().map(|(rel, raw)| (rel.as_str(), mod_decls(raw, &strip(raw)))).collect();
    let resolve = |rel: &str, d: &ModDecl| -> Vec<String> {
        let dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
        let stem = rel.rsplit('/').next().unwrap().trim_end_matches(".rs");
        let base = if stem == "mod" || stem == "main" || stem == "lib" { dir.to_string() } else { format!("{dir}/{stem}") };
        match &d.path {
            Some(p) => vec![format!("{dir}/{p}")],
            None => vec![format!("{base}/{}.rs", d.name), format!("{base}/{}/mod.rs", d.name)],
        }
    };
    let under_test = |test: &[String], rel: &str| {
        test.iter().any(|t| {
            let folder = match t.strip_suffix("/mod.rs") {
                Some(f) => format!("{f}/"),
                None => format!("{}/", t.trim_end_matches(".rs")),
            };
            t == rel || rel.starts_with(&folder)
        })
    };
    let mut test: Vec<String> = Vec::new();
    loop {
        let before = test.len();
        for (rel, ds) in &decls {
            let in_test = under_test(&test, rel);
            for d in ds.iter().filter(|d| d.test || in_test) {
                for cand in resolve(rel, d) {
                    if rels.contains(&cand.as_str()) && !test.contains(&cand) {
                        test.push(cand);
                    }
                }
            }
        }
        if test.len() == before {
            break;
        }
    }
    rels.iter().filter(|r| under_test(&test, r)).map(|r| r.to_string()).collect()
}

/// The production files below `dir` (relative to `root`: `src` or `crates/x/src`), cleaned, sorted by path.
pub fn production_sources(root: &Path, dir: &str) -> Vec<Source> {
    let mut paths = Vec::new();
    walk(&root.join(dir), &mut paths);
    paths.sort();
    let files: Vec<(String, String)> = paths.iter().map(|p| (rel_string(root, p), fs::read_to_string(p).unwrap())).collect();
    let tests = test_files(&files);
    files.into_iter().filter(|(rel, _)| !tests.contains(rel)).map(|(rel, raw)| Source { code: clean(&raw), rel }).collect()
}

/// The functions of cleaned text, nested ones too (an outer function's lines include the inner).
pub fn functions(code: &str) -> Vec<Func> {
    let c: Vec<char> = code.chars().collect();
    let mut line_of = Vec::with_capacity(c.len());
    let mut line = 1;
    for &ch in &c {
        line_of.push(line);
        if ch == '\n' {
            line += 1;
        }
    }
    // prefix[n] is the number of non-blank lines among the first n
    let mut prefix = vec![0usize];
    for l in code.lines() {
        prefix.push(prefix.last().unwrap() + usize::from(!l.trim().is_empty()));
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < c.len() {
        if !(c[i] == 'f' && c[i + 1] == 'n' && c[i + 2].is_whitespace() && (i == 0 || !is_ident(c[i - 1]))) {
            i += 1;
            continue;
        }
        let mut k = i + 2;
        while k < c.len() && c[k].is_whitespace() {
            k += 1;
        }
        let start = k;
        while k < c.len() && is_ident(c[k]) {
            k += 1;
        }
        if start == k || c[start].is_ascii_digit() {
            i += 2;
            continue;
        }
        let name: String = c[start..k].iter().collect();
        let sig_start = k;
        let mut body = None;
        while k < c.len() {
            match c[k] {
                '(' | '[' => k = matching(&c, k),
                '{' => {
                    body = Some(k);
                    break;
                }
                ';' => break,
                _ => {}
            }
            k += 1;
        }
        if let Some(open) = body {
            let close = matching(&c, open);
            let (first, last) = (line_of[i], line_of[close]);
            out.push(Func { name, line: first, code_lines: prefix[last.min(prefix.len() - 1)] - prefix[first - 1], signature: c[sig_start..open].iter().filter(|ch| !ch.is_whitespace()).collect() });
        }
        i = sig_start;
    }
    out
}
