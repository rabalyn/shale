//! The text scan that `tests/layers.rs` (DEV-124) and `tests/fn_length.rs` (DEV-125) share: the
//! production code of `src/` with comments and strings blanked and test code cut out, and the
//! functions of such a text. No `syn`: a small scanner, so the two tests need only `std`.
//!
//! What it does not see (the tests repeat the parts that matter to them):
//! - macro bodies are text like any other; a path made by `concat!` or `paste!` is not seen;
//! - test code is cut only as `#[cfg(test)]` and `#[cfg(all(test, ...))]` items, `#![cfg(test)]`
//!   files, and the files such an item declares (`mod x;`, also with `#[path]`); `any(test, ...)`
//!   and `not(test)` are production code;
//! - an item with a `#[cfg(test)]` attribute ends at its first top-level `{...}`, `;` or `,`, or
//!   where the block it stands in ends (a struct field, a call argument).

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

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Blanks comments and the content of strings and characters, keeping every newline and the length.
pub fn strip(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let blank = |ch: char| if ch == '\n' { '\n' } else { ' ' };
    let fill = |ch: char| if ch == '\n' { '\n' } else { 's' };
    while i < c.len() {
        let ch = c[i];
        let next = c.get(i + 1).copied();
        if ch == '/' && next == Some('/') {
            while i < c.len() && c[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if ch == '/' && next == Some('*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(c[i]));
                    i += 1;
                }
            }
        } else if let Some((open, hashes)) = raw_string_start(&c, i) {
            // r"..", r#".."#, br"..": the content runs to a quote followed by the same number of hashes
            for &p in &c[i..open] {
                out.push(p);
            }
            out.push('"');
            i = open + 1;
            while i < c.len() {
                if c[i] == '"' && (0..hashes).all(|k| c.get(i + 1 + k) == Some(&'#')) {
                    out.push('"');
                    for _ in 0..hashes {
                        out.push('#');
                    }
                    i += 1 + hashes;
                    break;
                }
                out.push(fill(c[i]));
                i += 1;
            }
        } else if ch == '"' {
            out.push('"');
            i += 1;
            while i < c.len() {
                if c[i] == '\\' {
                    out.push('s');
                    i += 1;
                    if i < c.len() {
                        out.push(fill(c[i]));
                        i += 1;
                    }
                } else if c[i] == '"' {
                    out.push('"');
                    i += 1;
                    break;
                } else {
                    out.push(fill(c[i]));
                    i += 1;
                }
            }
        } else if ch == '\'' {
            // a character literal, or a lifetime / label (`'a`, `'static`, `'outer:`)
            let close = if next == Some('\\') {
                (i + 3..c.len().min(i + 14)).find(|&k| c[k] == '\'')
            } else if c.get(i + 2) == Some(&'\'') && next != Some('\'') {
                Some(i + 2)
            } else {
                None
            };
            match close {
                Some(k) => {
                    out.push('\'');
                    for _ in i + 1..k {
                        out.push('s');
                    }
                    out.push('\'');
                    i = k + 1;
                }
                None => {
                    out.push('\'');
                    i += 1;
                }
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

/// At `i` the start of a raw string (`r"`, `r#"`, `br"`, ...): the index of its opening quote and
/// the number of hashes.
fn raw_string_start(c: &[char], i: usize) -> Option<(usize, usize)> {
    if i > 0 && is_ident(c[i - 1]) {
        return None;
    }
    let mut k = i;
    if c[k] == 'b' {
        k += 1;
    }
    if c.get(k) != Some(&'r') {
        return None;
    }
    k += 1;
    let mut hashes = 0;
    while c.get(k) == Some(&'#') {
        hashes += 1;
        k += 1;
    }
    (c.get(k) == Some(&'"')).then_some((k, hashes))
}

/// The index of the bracket that closes the one at `open` (`{`, `(` or `[`), in stripped text.
fn matching(c: &[char], open: usize) -> usize {
    let (o, cl) = match c[open] {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        _ => ('[', ']'),
    };
    let mut depth = 0;
    for (k, &ch) in c.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == cl {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
    }
    c.len().saturating_sub(1)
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

/// Is this attribute text (`#[...]`) the one of a test-only item?
fn is_test_attr(attr: &str) -> bool {
    let inner: String = attr.chars().filter(|ch| !ch.is_whitespace()).collect();
    inner == "#[cfg(test)]" || inner.starts_with("#[cfg(all(test,")
}

/// Blanks the items that only exist in a test build (`#[cfg(test)] mod tests { .. }`, a
/// `#[cfg(test)] fn`, `use`, `const`, ...); a file that has `#![cfg(test)]` becomes empty.
pub fn cut_tests(stripped: &str) -> String {
    let c: Vec<char> = stripped.chars().collect();
    let mut keep: Vec<bool> = vec![true; c.len()];
    let mut i = 0;
    while i + 1 < c.len() {
        if c[i] != '#' {
            i += 1;
            continue;
        }
        let inner = c[i + 1] == '!';
        let open = if inner { i + 2 } else { i + 1 };
        if c.get(open) != Some(&'[') {
            i += 1;
            continue;
        }
        let close = matching(&c, open);
        let attr: String = c[i..=close].iter().collect();
        if inner {
            let compact: String = attr.chars().filter(|ch| !ch.is_whitespace()).collect();
            if compact == "#![cfg(test)]" {
                return stripped.chars().map(|ch| if ch == '\n' { '\n' } else { ' ' }).collect();
            }
            i = close + 1;
            continue;
        }
        if !is_test_attr(&attr) {
            i = close + 1;
            continue;
        }
        // further attributes, then the item: up to its first top-level `{..}` or `;`
        let mut k = close + 1;
        loop {
            while k < c.len() && c[k].is_whitespace() {
                k += 1;
            }
            if c.get(k) == Some(&'#') && c.get(k + 1) == Some(&'[') {
                k = matching(&c, k + 1) + 1;
            } else {
                break;
            }
        }
        // an item may hold commas (`fn f<A, B>()`), a field or an argument ends at its comma
        let word = first_word(&c, k);
        let is_item = ["fn", "mod", "use", "impl", "struct", "enum", "trait", "const", "static", "type", "unsafe", "async", "extern", "macro_rules"].contains(&word.as_str());
        let mut end = k;
        while end < c.len() {
            match c[end] {
                '(' | '[' => end = matching(&c, end),
                '{' => {
                    end = matching(&c, end);
                    break;
                }
                ';' => break,
                ',' if !is_item => break,
                // the end of the block or list the attribute stands in (a field, an argument)
                '}' | ')' | ']' => {
                    end -= 1;
                    break;
                }
                _ => {}
            }
            end += 1;
        }
        for flag in keep.iter_mut().take(end + 1).skip(i) {
            *flag = false;
        }
        i = end + 1;
    }
    c.iter().zip(&keep).map(|(&ch, &kept)| if kept || ch == '\n' { ch } else { ' ' }).collect()
}

/// The first word at `k`, after a `pub` or `pub(...)`.
fn first_word(c: &[char], k: usize) -> String {
    let word = |from: usize| -> (String, usize) {
        let from = (from..c.len()).find(|&j| !c[j].is_whitespace()).unwrap_or(c.len());
        let w: String = c[from..].iter().take_while(|ch| is_ident(**ch)).collect();
        let len = w.len();
        (w, from + len)
    };
    let (w, after) = word(k);
    if w != "pub" {
        return w;
    }
    let next = (after..c.len()).find(|&j| !c[j].is_whitespace()).unwrap_or(c.len());
    word(if c.get(next) == Some(&'(') { matching(c, next) + 1 } else { after }).0
}

/// Comments, strings and test items gone: what the scans read.
pub fn clean(src: &str) -> String {
    cut_tests(&strip(src))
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
