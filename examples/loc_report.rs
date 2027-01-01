//! A lines-of-code report in Markdown (DEV-044, #628).
//!
//! `cargo run --example loc_report -- [--root DIR] [--config FILE] [--out FILE] [--no-history]`
//!
//! Shale is a bin-only crate, so this program cannot use its code: it needs only `std`, `serde`
//! and `toml`. It follows the module tree from `src/main.rs`, so every `.rs` file of `src/` belongs
//! to one *feature* (its top-level module), counts each line as blank, comment, production code or
//! test code, groups the features into *featuresets* (`tools/loc-report/featuresets.toml`) and
//! writes the numbers as Markdown tables. The output has no timestamp, so the same tree gives the
//! same report.
//!
//! The report starts with a chart of the lines of code per `v*` tag (DEV-046, #669): each tag's
//! `src/`, `tests/` and `crates/` are extracted with `git archive` and counted by the same rules. The
//! counts are kept in `loc-history.tsv` next to the report (tags never move), the chart is written as
//! `loc-history.svg` over a true time axis (`loc_report_parts/timeline.rs`). Commits listed in `tools/loc-report/points.toml` are points of the chart like
//! tags (DEV-244); the lines per feature between them (DEV-245) are kept in `loc-features.tsv`; the
//! add-on crates are counted as well (DEV-246). The code of these three is in `loc_report_parts/`.
//! `tools/loc-report/repeats.toml`, kept by hand, names commits that hold work a second time: they
//! are left out of the lines per feature.
//!
//! `tools/loc-report/milestones.toml`, kept by hand, names the big features that came with a tag
//! (DEV-129, #1129): the chart marks those tags with numbers and a legend, the table has a column
//! for them.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

// the helpers that the size report (examples/size_report.rs, BUILD-045) draws its charts with too
#[path = "report_common/mod.rs"]
mod report_common;
use report_common::{nice_scale, spaced, write_if_changed, xml_escape};
// the add-on crates, the points without a tag and the lines per feature (DEV-244 to DEV-246)
#[path = "loc_report_parts/crates.rs"]
mod crates;
#[path = "loc_report_parts/features.rs"]
mod features;
#[cfg(test)]
#[path = "loc_report_parts/tests.rs"]
mod part_tests;
#[path = "loc_report_parts/points.rs"]
mod points;
// where the things of the chart go (DEV-046, DEV-129)
#[path = "loc_report_parts/timeline.rs"]
mod timeline;
use crates::scan_crates;
use features::{count_missing, features_section, features_tsv, load_feature_list, load_repeats, parse_features_tsv};
use points::{commit_times, load_points, sort_rows, PointDef};
use timeline::{columns, iso_offset, labelled, marker_centres, moment_text, row_seconds, ticks, x_of, Point};

/// The pseudo-feature of the test modules that belong to no feature (`ui_test_support`).
const SHARED: &str = "Shared test support";

const USAGE: &str = "usage: cargo run --example loc_report -- [--root DIR] [--config FILE] [--out FILE] [--no-history]\n\n  --out FILE    write the report to FILE, and loc-history.svg and loc-history.tsv next to it\n  --no-history  leave the chart of the lines of code per tag out (needs no git)";

/// The version of the counting rules. `loc-history.tsv` names the version it was counted with; when
/// the rules change (a new kind of line, another way to classify code), raise it, and every tag is
/// counted again.
const RULES_VERSION: &str = "2";
const SVG_NAME: &str = "loc-history.svg";
const TSV_NAME: &str = "loc-history.tsv";
const FEATURES_NAME: &str = "loc-features.tsv";

// ---- the lexer: which lines hold code, which only comments ----

/// A token of the little lexer: only what the module and `#[cfg(test)]` scans need.
#[derive(Debug, Clone, PartialEq)]
enum Tk {
    Ident(String),
    Punct(char),
    /// A plain string literal, its text between the quotes as written.
    Str(String),
    /// Any other literal: a number, a raw string, a char, a lifetime.
    Lit,
}

#[derive(Debug, Clone)]
struct Tok {
    kind: Tk,
    /// The 0-based line the token starts on.
    line: usize,
}

/// What a line holds besides whitespace.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct LineFlags {
    code: bool,
    comment: bool,
}

struct Lexed {
    tokens: Vec<Tok>,
    lines: Vec<LineFlags>,
}

struct Lexer {
    c: Vec<char>,
    i: usize,
    line: usize,
    out: Lexed,
}

impl Lexer {
    fn peek(&self, n: usize) -> Option<char> {
        self.c.get(self.i + n).copied()
    }

    /// Takes one character that belongs to code (a string's inside included), marking its line.
    fn bump_code(&mut self) -> char {
        self.out.lines[self.line].code = true;
        self.bump()
    }

    fn bump(&mut self) -> char {
        let ch = self.c[self.i];
        self.i += 1;
        if ch == '\n' {
            self.line += 1;
        }
        ch
    }

    fn push(&mut self, kind: Tk, line: usize) {
        self.out.tokens.push(Tok { kind, line });
    }

    fn line_comment(&mut self) {
        self.out.lines[self.line].comment = true;
        while self.peek(0).is_some_and(|ch| ch != '\n') {
            self.i += 1;
        }
    }

    /// A block comment, which nests in Rust: every line it spans holds comment text.
    fn block_comment(&mut self) {
        let mut depth = 0;
        while self.i < self.c.len() {
            self.out.lines[self.line].comment = true;
            match (self.c[self.i], self.peek(1)) {
                ('/', Some('*')) => {
                    depth += 1;
                    self.i += 2;
                }
                ('*', Some('/')) => {
                    depth -= 1;
                    self.i += 2;
                    if depth == 0 {
                        return;
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// A string with escapes, `self.i` at its opening quote.
    fn string(&mut self) {
        let line = self.line;
        self.bump_code();
        let mut text = String::new();
        while self.i < self.c.len() {
            let ch = self.bump_code();
            match ch {
                '"' => break,
                '\\' if self.i < self.c.len() => {
                    text.push(ch);
                    text.push(self.bump_code());
                }
                _ => text.push(ch),
            }
        }
        self.push(Tk::Str(text), line);
    }

    /// A raw string with `hashes` `#`, `self.i` at the first `#` or the opening quote.
    fn raw_string(&mut self, hashes: usize) {
        let line = self.line;
        for _ in 0..=hashes {
            self.bump_code();
        }
        while self.i < self.c.len() {
            if self.bump_code() == '"' && (0..hashes).all(|n| self.peek(n) == Some('#')) {
                for _ in 0..hashes {
                    self.bump_code();
                }
                break;
            }
        }
        self.push(Tk::Lit, line);
    }

    /// `'a'` and `'\n'` are chars, `'a` and `'static` are lifetimes; `self.i` is at the `'`.
    fn char_or_lifetime(&mut self) {
        let line = self.line;
        self.bump_code();
        if self.peek(0) == Some('\\') {
            // The backslash and the character it escapes (it may be a quote), then up to the end.
            self.bump_code();
            if self.i < self.c.len() {
                self.bump_code();
            }
            while self.i < self.c.len() && self.bump_code() != '\'' {}
        } else if self.peek(1) == Some('\'') && self.peek(0) != Some('\'') {
            self.bump_code();
            self.bump_code();
        } else {
            while self.peek(0).is_some_and(|ch| ch.is_alphanumeric() || ch == '_') {
                self.bump_code();
            }
        }
        self.push(Tk::Lit, line);
    }

    fn ident_chars(&mut self) -> String {
        let mut name = String::new();
        while self.peek(0).is_some_and(|ch| ch.is_alphanumeric() || ch == '_') {
            name.push(self.bump_code());
        }
        name
    }

    /// An identifier, or the prefix of a raw, byte or C string (`r#"`, `b"`, `br"`, `c"`) or of a
    /// byte char (`b'x'`).
    fn ident_or_prefixed(&mut self) {
        let line = self.line;
        let name = self.ident_chars();
        let hashes = (0..).take_while(|&n| self.peek(n) == Some('#')).count();
        match (name.as_str(), self.peek(0)) {
            ("r" | "br" | "cr", Some('"' | '#')) if self.peek(hashes) == Some('"') => self.raw_string(hashes),
            ("r", Some('#')) if hashes == 1 => {
                self.bump_code();
                let raw = self.ident_chars();
                self.push(Tk::Ident(raw), line);
            }
            ("b" | "c", Some('"')) => self.string(),
            ("b", Some('\'')) => self.char_or_lifetime(),
            _ => self.push(Tk::Ident(name), line),
        }
    }
}

/// Lexes Rust source into tokens and, for every line, whether it holds code and/or comment text.
fn lex(text: &str) -> Lexed {
    let lines = vec![LineFlags::default(); text.matches('\n').count() + 1];
    let mut lx = Lexer { c: text.chars().collect(), i: 0, line: 0, out: Lexed { tokens: Vec::new(), lines } };
    while let Some(ch) = lx.peek(0) {
        let line = lx.line;
        match ch {
            _ if ch.is_whitespace() => {
                lx.bump();
            }
            '/' if lx.peek(1) == Some('/') => lx.line_comment(),
            '/' if lx.peek(1) == Some('*') => lx.block_comment(),
            '"' => lx.string(),
            '\'' => lx.char_or_lifetime(),
            _ if ch.is_alphabetic() || ch == '_' => lx.ident_or_prefixed(),
            _ if ch.is_ascii_digit() => {
                while lx.peek(0).is_some_and(|d| d.is_alphanumeric() || d == '_') {
                    lx.bump_code();
                }
                lx.push(Tk::Lit, line);
            }
            _ => {
                lx.bump_code();
                lx.push(Tk::Punct(ch), line);
            }
        }
    }
    lx.out
}

// ---- attributes, `#[cfg(test)]` items and module declarations ----

/// An attribute `#[…]` or `#![…]` found in the tokens.
struct Attr {
    inner: bool,
    /// The tokens between the brackets.
    start: usize,
    end: usize,
    /// The index after the closing bracket.
    next: usize,
}

fn is_punct(t: &[Tok], at: usize, ch: char) -> bool {
    t.get(at).is_some_and(|tok| tok.kind == Tk::Punct(ch))
}

fn ident_at(t: &[Tok], at: usize) -> Option<&str> {
    match t.get(at).map(|tok| &tok.kind) {
        Some(Tk::Ident(name)) => Some(name),
        _ => None,
    }
}

fn attr_at(t: &[Tok], at: usize) -> Option<Attr> {
    if !is_punct(t, at, '#') {
        return None;
    }
    let inner = is_punct(t, at + 1, '!');
    let open = at + 1 + usize::from(inner);
    if !is_punct(t, open, '[') {
        return None;
    }
    let mut depth = 0;
    for (k, tok) in t.iter().enumerate().skip(open) {
        match tok.kind {
            Tk::Punct('[') => depth += 1,
            Tk::Punct(']') => {
                depth -= 1;
                if depth == 0 {
                    return Some(Attr { inner, start: open + 1, end: k, next: k + 1 });
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether a `cfg` predicate is true only in a test build: `test`, `all(test, …)`; not `any(…)`
/// (it holds without `test`) and not `not(…)`.
fn pred_is_test(t: &[Tok], p: &mut usize) -> bool {
    let Some(name) = ident_at(t, *p) else {
        *p += 1;
        return false;
    };
    *p += 1;
    if is_punct(t, *p, '(') {
        *p += 1;
        let mut kids = Vec::new();
        while *p < t.len() && !is_punct(t, *p, ')') {
            kids.push(pred_is_test(t, p));
            if is_punct(t, *p, ',') {
                *p += 1;
            }
        }
        *p += 1;
        match name {
            "all" => kids.iter().any(|&k| k),
            "any" => !kids.is_empty() && kids.iter().all(|&k| k),
            _ => false,
        }
    } else if is_punct(t, *p, '=') {
        *p += 2;
        false
    } else {
        name == "test"
    }
}

/// Whether the tokens inside an attribute's brackets are a `cfg(…)` that holds only for tests.
fn cfg_is_test(attr: &[Tok]) -> bool {
    ident_at(attr, 0) == Some("cfg") && is_punct(attr, 1, '(') && pred_is_test(attr, &mut 2)
}

/// The end of the item that starts at `from` (after its attributes): the token that closes its
/// braces, ends it with `;` or `,`, or the one before the closer of the block it sits in.
fn item_end(t: &[Tok], from: usize) -> usize {
    let mut k = from;
    if ident_at(t, k) == Some("pub") {
        k += 1;
        if is_punct(t, k, '(') {
            while k < t.len() && !is_punct(t, k, ')') {
                k += 1;
            }
            k += 1;
        }
    }
    let kw = ident_at(t, k);
    let semi_only = match kw {
        Some("use" | "static" | "type" | "let") => true,
        Some("const") => !matches!(ident_at(t, k + 1), Some("fn" | "unsafe" | "async" | "extern")),
        _ => false,
    };
    // A field, a variant or an argument ends at its comma; an item keyword's commas are generics.
    let comma_ends = !semi_only && !matches!(kw, Some("fn" | "impl" | "struct" | "enum" | "trait" | "mod" | "extern" | "unsafe" | "async" | "union" | "macro_rules" | "const"));
    let mut depth = 0i32;
    let mut j = from;
    while j < t.len() {
        match t[j].kind {
            Tk::Punct('(' | '[' | '{') => depth += 1,
            Tk::Punct(')' | ']') | Tk::Punct('}') if depth == 0 => return j.saturating_sub(1),
            Tk::Punct(')' | ']') => depth -= 1,
            Tk::Punct('}') => {
                depth -= 1;
                if depth == 0 && !semi_only {
                    if ident_at(t, j + 1) == Some("else") {
                        j += 1;
                        continue;
                    }
                    return if is_punct(t, j + 1, ';') { j + 1 } else { j };
                }
            }
            Tk::Punct(';') if depth == 0 => return j,
            Tk::Punct(',') if depth == 0 && comma_ends => return j,
            _ => {}
        }
        j += 1;
    }
    t.len().saturating_sub(1)
}

/// The line ranges (0-based, inclusive) of the items marked `#[cfg(test)]`, attributes included.
/// An inner `#![cfg(test)]` marks the whole file.
fn test_ranges(t: &[Tok]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let Some(first) = attr_at(t, i) else {
            i += 1;
            continue;
        };
        if first.inner {
            if cfg_is_test(&t[first.start..first.end]) {
                out.push((0, usize::MAX));
            }
            i = first.next;
            continue;
        }
        let (mut j, mut test) = (i, false);
        while let Some(a) = attr_at(t, j).filter(|a| !a.inner) {
            test |= cfg_is_test(&t[a.start..a.end]);
            j = a.next;
        }
        if test {
            let end = item_end(t, j).max(i);
            out.push((t[i].line, t[end].line));
            i = end + 1;
        } else {
            i = j;
        }
    }
    out
}

/// A `mod name;` declaration of a file.
#[derive(Debug, Clone, PartialEq)]
struct ModDecl {
    name: String,
    /// Declared under a `#[cfg(test)]` (or `all(test, …)`) attribute.
    cfg_test: bool,
    /// The `#[path = "…"]` attribute, when there is one.
    path: Option<String>,
    /// The inline modules (`mod x { … }`) around the declaration, outermost first: its file is below their folders.
    inline: Vec<String>,
}

/// The `mod name;` declarations of a file, also those inside an inline `mod x { … }` (which has no file of its
/// own: its declarations look for their files below a folder `x/`, and are test code where `x` is).
fn mod_decls(t: &[Tok]) -> Vec<ModDecl> {
    let mut out = Vec::new();
    let (mut cfg_test, mut path) = (false, None);
    let (mut depth, mut i) = (0i32, 0);
    // the inline modules still open: the depth of their body, their name and whether they are test code
    let mut open: Vec<(i32, String, bool)> = Vec::new();
    while i < t.len() {
        if let Some(a) = attr_at(t, i) {
            let inner = &t[a.start..a.end];
            if depth == open.last().map_or(0, |o| o.0) && !a.inner {
                cfg_test |= cfg_is_test(inner);
                if let [Tok { kind: Tk::Ident(p), .. }, Tok { kind: Tk::Punct('='), .. }, Tok { kind: Tk::Str(s), .. }] = inner {
                    if p == "path" {
                        path = Some(s.clone());
                    }
                }
            }
            i = a.next;
            continue;
        }
        match &t[i].kind {
            Tk::Punct('{') | Tk::Punct('}') => {
                depth += if t[i].kind == Tk::Punct('{') { 1 } else { -1 };
                if open.last().is_some_and(|o| o.0 > depth) {
                    open.pop();
                }
                (cfg_test, path) = (false, None);
            }
            Tk::Punct(';') if depth == open.last().map_or(0, |o| o.0) => (cfg_test, path) = (false, None),
            Tk::Ident(kw) if kw == "mod" && depth == open.last().map_or(0, |o| o.0) && is_punct(t, i + 2, ';') => {
                if let Some(name) = ident_at(t, i + 1) {
                    let inline = open.iter().map(|o| o.1.clone()).collect();
                    out.push(ModDecl { name: name.to_string(), cfg_test: cfg_test || open.iter().any(|o| o.2), path: path.take(), inline });
                }
                cfg_test = false;
                i += 2;
            }
            Tk::Ident(kw) if kw == "mod" && depth == open.last().map_or(0, |o| o.0) && is_punct(t, i + 2, '{') => {
                if let Some(name) = ident_at(t, i + 1) {
                    open.push((depth + 1, name.to_string(), cfg_test || open.iter().any(|o| o.2)));
                }
                (cfg_test, path) = (false, None);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

// ---- counting ----

/// Lines of one file by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Counts {
    blank: usize,
    comment: usize,
    prod: usize,
    test: usize,
}

/// Counts the lines of a Rust file and lists its `mod x;` declarations. `whole_test`: the file's
/// module was declared under `#[cfg(test)]`, so all its code is test code.
fn analyze(text: &str, whole_test: bool) -> (Counts, Vec<ModDecl>) {
    let lexed = lex(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut in_test = vec![whole_test; lines.len()];
    for (a, b) in test_ranges(&lexed.tokens) {
        for flag in in_test.iter_mut().take(b.saturating_add(1)).skip(a) {
            *flag = true;
        }
    }
    let mut counts = Counts::default();
    for (n, line) in lines.iter().enumerate() {
        if lexed.lines[n].code {
            if in_test[n] {
                counts.test += 1;
            } else {
                counts.prod += 1;
            }
        } else if line.trim().is_empty() {
            counts.blank += 1;
        } else {
            counts.comment += 1;
        }
    }
    (counts, mod_decls(&lexed.tokens))
}

/// Counts the lines of a shell script: `#` lines are comments (the shebang is code).
fn analyze_shell(text: &str) -> Counts {
    let mut counts = Counts::default();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            counts.blank += 1;
        } else if t.starts_with('#') && !(n == 0 && t.starts_with("#!")) {
            counts.comment += 1;
        } else {
            counts.prod += 1;
        }
    }
    counts
}

/// The numbers of a row of the report.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Stats {
    files: usize,
    prod: usize,
    test: usize,
    comments: usize,
    blank: usize,
}

impl Stats {
    fn of_file(c: Counts) -> Stats {
        Stats { files: 1, prod: c.prod, test: c.test, comments: c.comment, blank: c.blank }
    }

    fn add(&mut self, o: &Stats) {
        self.files += o.files;
        self.prod += o.prod;
        self.test += o.test;
        self.comments += o.comments;
        self.blank += o.blank;
    }

    fn lines(&self) -> usize {
        self.prod + self.test + self.comments + self.blank
    }

    fn code(&self) -> usize {
        self.prod + self.test
    }
}

fn sum<'a>(stats: impl IntoIterator<Item = &'a Stats>) -> Stats {
    let mut total = Stats::default();
    for s in stats {
        total.add(s);
    }
    total
}

/// `part` of `whole` as a whole percent, `–` when there is no whole.
fn percent(part: usize, whole: usize) -> String {
    (part * 100 + whole / 2).checked_div(whole).map_or("–".to_string(), |p| format!("{p}%"))
}

// ---- reading the tree ----

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn read(root: &Path, rel: &str) -> Result<String, String> {
    fs::read_to_string(root.join(rel)).map_err(|e| format!("cannot read {rel}: {e}"))
}

/// The files below `dir` (relative to `root`) with the extension `ext`, sorted, as `/` paths. A
/// missing folder has none.
fn list_files(root: &Path, dir: &str, ext: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(root.join(dir)) else { return out };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = join(dir, &name);
        if entry.path().is_dir() {
            if !["target", ".git", "node_modules"].contains(&name.as_str()) {
                out.extend(list_files(root, &rel, ext));
            }
        } else if name.rsplit_once('.').is_some_and(|(_, e)| e == ext) {
            out.push(rel);
        }
    }
    out.sort();
    out
}

/// The file of `mod name;` declared in `parent`, and whether that file is a `mod.rs`-like file
/// (its own `mod y;` declarations are then looked up next to it). Rust looks for `name.rs` and
/// `name/mod.rs` below the folder of the declaring file (below `parent_stem/` when the parent is
/// no `mod.rs`); `#[path]` is relative to the declaring file's folder.
fn find_module(root: &Path, parent: &str, parent_mod_rs: bool, decl: &ModDecl) -> Result<(String, bool), String> {
    let (dir, file) = parent.rsplit_once('/').unwrap_or(("", parent));
    if let Some(path) = &decl.path {
        let rel = join(dir, path);
        return if root.join(&rel).is_file() { Ok((rel, true)) } else { Err(format!("{parent}: #[path = \"{path}\"] of `mod {}` names no file ({rel})", decl.name)) };
    }
    let mut base = if parent_mod_rs { dir.to_string() } else { join(dir, file.trim_end_matches(".rs")) };
    for inline in &decl.inline {
        base = join(&base, inline);
    }
    let plain = join(&base, &format!("{}.rs", decl.name));
    let nested = join(&base, &format!("{}/mod.rs", decl.name));
    if root.join(&plain).is_file() {
        Ok((plain, false))
    } else if root.join(&nested).is_file() {
        Ok((nested, true))
    } else {
        Err(format!("{parent}: `mod {};` has no file (looked for {plain} and {nested})", decl.name))
    }
}

/// One source file reached from `main.rs`.
struct Source {
    rel: String,
    /// The feature it belongs to, or `SHARED`.
    feature: String,
    /// Its top-level module (`main` for `main.rs`).
    module: String,
    counts: Counts,
    /// The whole file is test code (its module is declared under `#[cfg(test)]`).
    test: bool,
}

/// Reads `rel` and every file below it, in module order.
fn walk(root: &Path, rel: &str, mod_rs: bool, feature: &str, module: &str, test: bool, out: &mut Vec<Source>) -> Result<(), String> {
    if out.iter().any(|s| s.rel == rel) {
        return Ok(());
    }
    let (counts, decls) = analyze(&read(root, rel)?, test);
    out.push(Source { rel: rel.to_string(), feature: feature.to_string(), module: module.to_string(), counts, test });
    for decl in decls {
        let (child, child_mod_rs) = find_module(root, rel, mod_rs, &decl)?;
        walk(root, &child, child_mod_rs, feature, module, test || decl.cfg_test, out)?;
    }
    Ok(())
}

/// The feature a top-level module belongs to: itself, or for a `…_tests` module declared under
/// `#[cfg(test)]` the longest production module that is a prefix of its name before `_tests` (on
/// `_` boundaries), else `SHARED`.
fn owner(decl: &ModDecl, top: &[ModDecl]) -> String {
    if !decl.cfg_test {
        return decl.name.clone();
    }
    let mut cand = decl.name.strip_suffix("_tests");
    while let Some(c) = cand {
        if top.iter().any(|d| !d.cfg_test && d.name == c) {
            return c.to_string();
        }
        cand = c.rfind('_').map(|p| &c[..p]);
    }
    SHARED.to_string()
}

/// What the scan of `src/` found.
#[derive(Debug, Default, PartialEq)]
struct SrcScan {
    features: BTreeMap<String, Stats>,
    /// The modules of `SHARED`.
    shared: BTreeMap<String, Stats>,
    /// `.rs` files of `src/` that no `mod` declaration reaches.
    unreached: Vec<String>,
}

/// The files of `src/` that the module tree reaches.
fn src_sources(root: &Path) -> Result<Vec<Source>, String> {
    let mut files = Vec::new();
    let (counts, top) = analyze(&read(root, "src/main.rs")?, false);
    files.push(Source { rel: "src/main.rs".into(), feature: "main".into(), module: "main".into(), counts, test: false });
    for decl in &top {
        let (child, mod_rs) = find_module(root, "src/main.rs", true, decl)?;
        walk(root, &child, mod_rs, &owner(decl, &top), &decl.name, decl.cfg_test, &mut files)?;
    }
    Ok(files)
}

fn scan_src(root: &Path) -> Result<SrcScan, String> {
    let files = src_sources(root)?;
    let mut scan = SrcScan::default();
    for f in &files {
        let map = if f.feature == SHARED { &mut scan.shared } else { &mut scan.features };
        let key = if f.feature == SHARED { &f.module } else { &f.feature };
        map.entry(key.clone()).or_default().add(&Stats::of_file(f.counts));
    }
    let reached: BTreeSet<&str> = files.iter().map(|f| f.rel.as_str()).collect();
    scan.unreached = list_files(root, "src", "rs").into_iter().filter(|f| !reached.contains(f.as_str())).collect();
    Ok(scan)
}

/// `tests/**/*.rs` as test code, one row per `tests/x.rs` or `tests/x/` (named `x`).
fn scan_integration(root: &Path) -> Result<BTreeMap<String, Stats>, String> {
    let mut rows: BTreeMap<String, Stats> = BTreeMap::new();
    for rel in list_files(root, "tests", "rs") {
        let name = rel["tests/".len()..].split('/').next().unwrap_or_default().trim_end_matches(".rs").to_string();
        rows.entry(name).or_default().add(&Stats::of_file(analyze(&read(root, &rel)?, true).0));
    }
    Ok(rows)
}

/// Shell scripts as code (`prod`), one row per folder.
fn scan_tooling(root: &Path) -> Result<BTreeMap<String, Stats>, String> {
    let mut rows: BTreeMap<String, Stats> = BTreeMap::new();
    for dir in ["scripts", ".forgejo/scripts", "tests", "tools"] {
        for rel in list_files(root, dir, "sh") {
            let folder = rel.rsplit_once('/').map_or("", |(d, _)| d).to_string();
            rows.entry(folder).or_default().add(&Stats::of_file(analyze_shell(&read(root, &rel)?)));
        }
    }
    Ok(rows)
}

fn git_commit(root: &Path) -> Option<String> {
    let out = Command::new("git").args(["rev-parse", "--short", "HEAD"]).current_dir(root).output().ok()?;
    let commit = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !commit.is_empty()).then_some(commit)
}

// ---- featuresets ----

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetDef {
    name: String,
    features: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    set: Vec<SetDef>,
}

/// A featureset with its features, biggest first.
#[derive(Debug, PartialEq)]
struct SetRow {
    name: String,
    features: Vec<(String, Stats)>,
    total: Stats,
}

/// Everything the report shows, so rendering needs no file system.
#[derive(Debug, PartialEq)]
struct Report {
    commit: Option<String>,
    /// Biggest first.
    sets: Vec<SetRow>,
    /// Features no set lists.
    other: Vec<(String, Stats)>,
    shared: Vec<(String, Stats)>,
    integration: Vec<(String, Stats)>,
    tooling: Vec<(String, Stats)>,
    unreached: Vec<String>,
    /// The add-on crates (DEV-246), biggest first.
    crates: Vec<(String, Stats)>,
    /// The rendered section "Lines of code per tag" (DEV-046), none with `--no-history`.
    history: Option<String>,
}

/// Rows biggest (production plus test code) first, then by name.
fn by_size(rows: impl IntoIterator<Item = (String, Stats)>) -> Vec<(String, Stats)> {
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by(|a, b| b.1.code().cmp(&a.1.code()).then_with(|| a.0.cmp(&b.0)));
    rows
}

fn build_report(scan: SrcScan, integration: BTreeMap<String, Stats>, tooling: BTreeMap<String, Stats>, config: &Config, commit: Option<String>) -> Result<Report, String> {
    let mut listed: BTreeMap<&str, &str> = BTreeMap::new();
    let mut sets = Vec::new();
    for set in &config.set {
        let mut features = Vec::new();
        for name in &set.features {
            let Some(stats) = scan.features.get(name) else {
                return Err(format!("the feature `{name}` of the set `{}` is no top-level module of src/ (a feature is a module of src/main.rs that is not only for tests)", set.name));
            };
            if let Some(first) = listed.insert(name, &set.name) {
                return Err(format!("the feature `{name}` is listed twice: in the sets `{first}` and `{}`", set.name));
            }
            features.push((name.clone(), *stats));
        }
        let total = sum(features.iter().map(|(_, s)| s));
        sets.push(SetRow { name: set.name.clone(), features: by_size(features), total });
    }
    sets.sort_by(|a, b| b.total.code().cmp(&a.total.code()).then_with(|| a.name.cmp(&b.name)));
    let other = scan.features.iter().filter(|(name, _)| !listed.contains_key(name.as_str())).map(|(n, s)| (n.clone(), *s));
    Ok(Report { commit, sets, other: by_size(other), shared: by_size(scan.shared), integration: by_size(integration), tooling: by_size(tooling), unreached: scan.unreached, crates: Vec::new(), history: None })
}

// ---- rendering ----

const COLUMNS: &str = "| Files | Production | Tests | Comments | Blank | Total | Test share |\n|---|---:|---:|---:|---:|---:|---:|---:|\n";

fn table_head(first: &str) -> String {
    format!("| {first} {COLUMNS}")
}

fn row(label: &str, s: &Stats, bold: bool) -> String {
    let cells = [s.files.to_string(), s.prod.to_string(), s.test.to_string(), s.comments.to_string(), s.blank.to_string(), s.lines().to_string(), percent(s.test, s.code())];
    let (label, cells) = if bold { (format!("**{label}**"), cells.map(|c| format!("**{c}**"))) } else { (label.to_string(), cells) };
    format!("| {label} | {} |\n", cells.join(" | "))
}

fn table(first: &str, rows: &[(String, Stats)], total: Option<&str>) -> String {
    let mut out = table_head(first);
    for (name, stats) in rows {
        out += &row(name, stats, false);
    }
    if let Some(label) = total {
        out += &row(label, &sum(rows.iter().map(|(_, s)| s)), true);
    }
    out
}

/// A table of files that are all code or all test (integration tests, scripts): no test columns.
fn plain_table(first: &str, rows: &[(String, Stats)], test: bool) -> String {
    let code = |s: &Stats| if test { s.test } else { s.prod };
    let line = |label: &str, s: &Stats, bold: bool| {
        let cells = [s.files.to_string(), code(s).to_string(), s.comments.to_string(), s.blank.to_string(), s.lines().to_string()];
        if bold {
            format!("| **{label}** | {} |\n", cells.map(|c| format!("**{c}**")).join(" | "))
        } else {
            format!("| {label} | {} |\n", cells.join(" | "))
        }
    };
    let mut out = format!("| {first} | Files | Code | Comments | Blank | Total |\n|---|---:|---:|---:|---:|---:|\n");
    for (name, stats) in rows {
        out += &line(name, stats, false);
    }
    out + &line("Total", &sum(rows.iter().map(|(_, s)| s)), true)
}

fn render(r: &Report) -> String {
    let all_src: Vec<Stats> = r.sets.iter().map(|s| s.total).chain(r.other.iter().map(|(_, s)| *s)).chain(r.shared.iter().map(|(_, s)| *s)).collect();
    let src = sum(&all_src);
    let integration = sum(r.integration.iter().map(|(_, s)| s));
    let tooling = sum(r.tooling.iter().map(|(_, s)| s));
    let comments = src.comments + integration.comments + tooling.comments;
    let blank = src.blank + integration.blank + tooling.blank;
    let total = src.lines() + integration.lines() + tooling.lines();
    let tests = src.test + integration.test;

    let mut out = String::from("# Lines of code\n\nGenerated by `cargo run --example loc_report` (DEV-044)");
    if let Some(commit) = &r.commit {
        let _ = write!(out, " at commit `{commit}`");
    }
    out += ". A line is blank, a comment (`//`, `///`, `//!`, `/* … */`) or code; code is test code inside a module declared under `#[cfg(test)]` or an item marked `#[cfg(test)]`, else production code. The test share is test code ÷ (production code + test code).\n\n";
    if let Some(history) = &r.history {
        out += history;
        out.push('\n');
    }

    out += "## Summary\n\n| | Lines |\n|---|---:|\n";
    for (label, n) in
        [("Production code", src.prod), ("Test code (unit tests, in `src/`)", src.test), ("Integration tests (`tests/`)", integration.test), ("Tooling (shell scripts)", tooling.prod), ("Comments", comments), ("Blank lines", blank)]
    {
        let _ = writeln!(out, "| {label} | {n} |");
    }
    let _ = writeln!(out, "| **Total lines** | **{total}** |");
    let _ = writeln!(out, "| Test share (unit and integration tests ÷ all Rust code) | {} |\n", percent(tests, src.prod + tests));

    out += "## Featuresets\n\nThe sets of `tools/loc-report/featuresets.toml`, biggest first, then the code no set lists and the test modules that belong to no feature.\n\n";
    let mut rows: Vec<(String, Stats)> = r.sets.iter().map(|s| (s.name.clone(), s.total)).collect();
    if !r.other.is_empty() {
        rows.push(("Other".to_string(), sum(r.other.iter().map(|(_, s)| s))));
    }
    if !r.shared.is_empty() {
        rows.push((SHARED.to_string(), sum(r.shared.iter().map(|(_, s)| s))));
    }
    out += &table("Featureset", &rows, Some("Total"));

    out += "\n## Features by featureset\n";
    for set in &r.sets {
        let _ = write!(out, "\n### {}\n\n{}", set.name, table("Feature", &set.features, Some("Total")));
    }
    if !r.shared.is_empty() {
        let _ = write!(out, "\n## {SHARED}\n\nTest modules of no feature (`ui_test_support`, a `…_tests` module without a module of that name), by top-level module.\n\n{}", table("Module", &r.shared, Some("Total")));
    }
    if !r.other.is_empty() {
        let names: Vec<String> = r.other.iter().map(|(n, _)| format!("`{n}`")).collect();
        let _ = write!(out, "\n## Other\n\nThese features are in no set of `tools/loc-report/featuresets.toml`: add {} to a `[[set]]`.\n\n{}", names.join(", "), table("Feature", &r.other, Some("Total")));
    }
    if !r.crates.is_empty() {
        let _ = write!(out, "\n## Add-on crates\n\nThe crates below `crates/`, one row each, their tests included (DEV-246); they are in none of the numbers above.\n\n{}", table("Crate", &r.crates, Some("Total")));
    }
    let _ = write!(out, "\n## Integration tests\n\n`tests/x.rs` and `tests/x/` are one row, `x`. All of it is test code.\n\n{}", plain_table("Test", &r.integration, true));
    let _ = write!(out, "\n## Tooling\n\nShell scripts of `scripts/`, `.forgejo/scripts/`, `tests/` and `tools/`, by folder; `#` lines are comments.\n\n{}", plain_table("Folder", &r.tooling, false));
    if !r.unreached.is_empty() {
        let _ = write!(out, "\n## Not reached from main.rs\n\nThese `.rs` files of `src/` are declared by no `mod` and are not counted:\n\n");
        for f in &r.unreached {
            let _ = writeln!(out, "- `{f}`");
        }
    }
    out
}

// ---- the lines of code per tag (DEV-046) ----

/// The counts of one tag.
#[derive(Debug, Clone, PartialEq)]
struct TagCount {
    tag: String,
    /// `YYYY-MM-DD`: the tagger's date of an annotated tag, else the commit's.
    date: String,
    /// The strict ISO time with its offset: that of `date`, or of a point's commit; empty when
    /// git does not have the commit and none was kept.
    time: String,
    /// Production code of `src/`.
    code: usize,
    /// Unit test code in `src/` plus all code of `tests/`.
    test: usize,
    /// Production code and test code of `crates/` (DEV-246).
    crate_code: usize,
    crate_test: usize,
    /// The big features that came with this tag (`milestones.toml`, DEV-129); not kept in the TSV.
    added: Vec<String>,
}

impl TagCount {
    /// `vX.Y.Z` is a release, `vX.Y.Z-rc.N` a check tag, anything else a point (DEV-244).
    fn is_release(&self) -> bool {
        self.tag.starts_with('v') && !self.tag.contains('-')
    }
}

/// The counted tags in the order of their dates, and the tags that could not be counted, with why.
#[derive(Debug, Default, PartialEq)]
struct History {
    rows: Vec<TagCount>,
    skipped: Vec<(String, String)>,
}

/// Runs git in `root` and returns its output, or its error text.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(root).args(args).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE").output().map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Whether `root` is the top folder of a git work tree.
fn is_git_root(root: &Path) -> bool {
    git(root, &["rev-parse", "--show-prefix"]).is_ok_and(|prefix| prefix.trim().is_empty())
}

/// The `v*` tags with their dates and times, oldest first.
fn list_tags(root: &Path) -> Result<Vec<(String, String, String)>, String> {
    let out = git(root, &["for-each-ref", "--sort=refname", "--sort=creatordate", "--format=%(refname:strip=2)\t%(creatordate:short)\t%(creatordate:iso-strict)", "refs/tags/v*"])?;
    Ok(out.lines().filter_map(|l| l.split_once('\t')).filter_map(|(tag, rest)| rest.split_once('\t').map(|(date, time)| (tag.to_string(), date.to_string(), time.to_string()))).collect())
}

/// A temporary folder, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir, String> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("loc_history_{}_{n}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Extracts `src/`, `tests/` and `crates/` of a tag or commit into `dest` (`git archive | tar -x`, no
/// checkout).
fn extract_tree(root: &Path, reference: &str, dest: &Path) -> Result<(), String> {
    let listing = git(root, &["ls-tree", "--name-only", reference])?;
    let dirs: Vec<&str> = ["src", "tests", "crates"].into_iter().filter(|d| listing.lines().any(|l| l == *d)).collect();
    if !dirs.contains(&"src") {
        return Err("it has no src/ folder".to_string());
    }
    let mut archive = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["archive", "--format=tar", reference])
        .args(&dirs)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run git archive: {e}"))?;
    let tar = Command::new("tar").arg("-x").arg("-C").arg(dest).stdin(archive.stdout.take().ok_or("git archive has no output")?).stderr(Stdio::null()).status().map_err(|e| format!("cannot run tar: {e}"))?;
    let archived = archive.wait().map_err(|e| format!("git archive: {e}"))?;
    if archived.success() && tar.success() {
        Ok(())
    } else {
        Err("git archive or tar failed".to_string())
    }
}

/// The lines of one tree.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TreeCount {
    code: usize,
    test: usize,
    crate_code: usize,
    crate_test: usize,
}

/// The code and test code of the tree below `dir` (`src/` and `tests/`, and apart from them
/// `crates/`), by the rules of DEV-044.
fn count_tree(dir: &Path) -> Result<TreeCount, String> {
    let scan = scan_src(dir)?;
    let src = sum(scan.features.values().chain(scan.shared.values()));
    let integration = sum(scan_integration(dir)?.values());
    let add_ons = sum(scan_crates(dir)?.values());
    Ok(TreeCount { code: src.prod, test: src.test + integration.test, crate_code: add_ons.prod, crate_test: add_ons.test })
}

fn count_ref(root: &Path, reference: &str) -> Result<TreeCount, String> {
    let dir = TempDir::new()?;
    extract_tree(root, reference, &dir.0)?;
    count_tree(&dir.0)
}

impl TagCount {
    fn counted(tag: String, date: String, time: String, n: TreeCount) -> TagCount {
        TagCount { tag, date, time, code: n.code, test: n.test, crate_code: n.crate_code, crate_test: n.crate_test, added: Vec::new() }
    }
}

const TSV_HEAD: &str = "tag\tdate\ttime\tcode\ttest\tcrates_code\tcrates_test";
/// The header of before the times were kept; such a file is still read.
const TSV_HEAD_UNTIMED: &str = "tag\tdate\tcode\ttest\tcrates_code\tcrates_test";

/// The text of `loc-history.tsv`: the rules version, a header and a line per tag or point.
fn tsv_text(rows: &[TagCount]) -> String {
    let mut out = format!("# loc-history rules={RULES_VERSION}\n{TSV_HEAD}\n");
    for r in rows {
        let _ = writeln!(out, "{}\t{}\t{}\t{}\t{}\t{}\t{}", r.tag, r.date, r.time, r.code, r.test, r.crate_code, r.crate_test);
    }
    out
}

/// The rows of a `loc-history.tsv`; none when it was counted by other rules or is malformed.
fn parse_tsv(text: &str) -> Option<Vec<TagCount>> {
    let mut lines = text.lines();
    if lines.next()? != format!("# loc-history rules={RULES_VERSION}") {
        return None;
    }
    let timed = match lines.next()? {
        TSV_HEAD => true,
        TSV_HEAD_UNTIMED => false,
        _ => return None,
    };
    let mut rows = Vec::new();
    for line in lines {
        let mut cells: Vec<&str> = line.split('\t').collect();
        let time = if timed && cells.len() > 2 { cells.remove(2) } else { "" };
        let [tag, date, code, test, crate_code, crate_test] = cells[..] else { return None };
        let n = TreeCount { code: code.parse().ok()?, test: test.parse().ok()?, crate_code: crate_code.parse().ok()?, crate_test: crate_test.parse().ok()? };
        rows.push(TagCount::counted(tag.into(), date.into(), time.into(), n));
    }
    Some(rows)
}

/// Counts every tag and point that `cache` does not hold; one that cannot be counted is skipped.
/// The times are those of git, also for a cached row.
fn collect_history(root: &Path, cache: &[TagCount], points: &[PointDef]) -> Result<History, String> {
    let mut history = History::default();
    let cached = |name: &str| cache.iter().find(|c| c.tag == name).cloned();
    for (tag, date, time) in list_tags(root)? {
        if let Some(row) = cached(&tag) {
            history.rows.push(TagCount { time, ..row });
            continue;
        }
        match count_ref(root, &format!("refs/tags/{tag}")) {
            Ok(n) => history.rows.push(TagCount::counted(tag, date, time, n)),
            Err(why) => history.skipped.push((tag, why)),
        }
    }
    let times = commit_times(root, points)?;
    for point in points {
        let name = point.name();
        let time = times.get(&name).cloned();
        if let Some(row) = cached(&name) {
            history.rows.push(TagCount { date: point.date.clone(), time: time.unwrap_or_else(|| row.time.clone()), ..row });
            continue;
        }
        match count_ref(root, &point.id) {
            Ok(n) => history.rows.push(TagCount::counted(name, point.date.clone(), time.unwrap_or_default(), n)),
            Err(why) => history.skipped.push((name, why)),
        }
    }
    sort_rows(&mut history.rows);
    Ok(history)
}

/// The file of the milestones, below the root (DEV-129).
const MILESTONES_REL: &str = "tools/loc-report/milestones.toml";

/// A tag of `milestones.toml` with the big features that came with it.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct MilestoneDef {
    name: String,
    added: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MilestoneFile {
    #[serde(default)]
    tag: Vec<MilestoneDef>,
}

/// The entries of a `milestones.toml`: every tag once, with one to three names that are not blank.
fn parse_milestones(text: &str) -> Result<Vec<MilestoneDef>, String> {
    let file: MilestoneFile = toml::from_str(text).map_err(|e| format!("{MILESTONES_REL} is wrong: {e}"))?;
    let mut seen = BTreeSet::new();
    for def in &file.tag {
        if !seen.insert(def.name.clone()) {
            return Err(format!("{MILESTONES_REL} has the tag `{}` twice", def.name));
        }
        if def.added.is_empty() || def.added.len() > 3 || def.added.iter().any(|a| a.trim().is_empty()) {
            return Err(format!("{MILESTONES_REL}: the tag `{}` needs one to three names in `added`, none of them empty", def.name));
        }
    }
    Ok(file.tag)
}

/// The milestones below `root`; a missing file means none.
fn load_milestones(root: &Path) -> Result<Vec<MilestoneDef>, String> {
    match fs::read_to_string(root.join(MILESTONES_REL)) {
        Ok(text) => parse_milestones(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("cannot read {MILESTONES_REL}: {e}")),
    }
}

/// `vX.Y.Z-rc.N` and `vX.Y.Z` as a number to compare: a release is after its rc tags. None for any
/// other name.
fn version_key(tag: &str) -> Option<(u64, u64, u64, u64)> {
    let rest = tag.strip_prefix('v')?;
    let (core, rc) = match rest.split_once("-rc.") {
        Some((core, n)) => (core, n.parse::<u64>().ok()?),
        None => (rest, u64::MAX),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, rc))
}

/// Puts the names of `defs` on the rows of their tags. A tag that exists but could not be counted
/// is fine (it is not in the chart); a tag of a version newer than the newest existing tag is
/// ignored, because it is the one that is about to be made; any other unknown tag is an error.
fn apply_milestones(history: &mut History, defs: Vec<MilestoneDef>) -> Result<(), String> {
    let newest = history.rows.iter().map(|r| r.tag.as_str()).chain(history.skipped.iter().map(|(t, _)| t.as_str())).filter_map(version_key).max();
    for def in defs {
        let names: Vec<String> = def.added.iter().map(|a| a.trim().to_string()).collect();
        if let Some(row) = history.rows.iter_mut().find(|r| r.tag == def.name) {
            row.added = names;
            continue;
        }
        let counted_not = history.skipped.iter().any(|(t, _)| *t == def.name);
        let future = version_key(&def.name).is_some_and(|key| Some(key) > newest);
        if !counted_not && !future {
            return Err(format!("{MILESTONES_REL} names the tag `{}`, which does not exist (only a version newer than the newest tag may be named before it is made)", def.name));
        }
    }
    Ok(())
}

/// The releases whose production code grew by 5 % or more since the previous release with no entry
/// at them or at a tag in between, with the growth in percent.
fn releases_without_milestones(rows: &[TagCount]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut previous: Option<&TagCount> = None;
    let mut entry_since = false;
    for r in rows {
        entry_since |= !r.added.is_empty();
        if !r.is_release() {
            continue;
        }
        let grown = previous.is_some_and(|p| p.code > 0 && r.code * 100 >= p.code * 105);
        if let (true, false, Some(p)) = (grown, entry_since, previous) {
            out.push((r.tag.clone(), r.code * 100 / p.code - 100));
        }
        previous = Some(r);
        entry_since = false;
    }
    out
}

/// An axis label: `0`, `20k`, `1.5k`, `700`.
fn tick_label(n: usize) -> String {
    if n >= 1000 && n.is_multiple_of(1000) {
        format!("{}k", n / 1000)
    } else if n >= 1000 && n.is_multiple_of(100) {
        format!("{}.{}k", n / 1000, n % 1000 / 100)
    } else {
        n.to_string()
    }
}

const SVG_W: f64 = 960.0;
/// The height without the legend of the markers: the plot, the dates and the release names.
const SVG_H: f64 = 440.0;
const PLOT_LEFT: f64 = 64.0;
const PLOT_RIGHT: f64 = SVG_W - 24.0;
const PLOT_TOP: f64 = 56.0;
const PLOT_BOTTOM: f64 = SVG_H - 92.0;
const TIP_W: f64 = 220.0;
const CODE_COLOR: &str = "#2563eb";
const TEST_COLOR: &str = "#ea580c";
const CRATE_COLOR: &str = "#16a34a";
/// The radius of a numbered marker (DEV-129).
const MARK_R: f64 = 8.0;
/// The legend of the markers has this many columns at most, each as wide as the plot allows.
const LEGEND_COLS: usize = 3;
const LEGEND_LEFT: f64 = 24.0;
const LEGEND_LINE: f64 = 14.0;

/// The legend below the plot: the entries (number and row) in the columns they are drawn in, and
/// the height it needs. Each entry has a line for the tag and one per name.
fn legend_columns<'a>(entries: &[(usize, &'a TagCount)]) -> (Vec<Vec<(usize, &'a TagCount)>>, f64) {
    let height = |r: &TagCount| LEGEND_LINE * (1 + r.added.len()) as f64 + 8.0;
    let per_column = entries.len().div_ceil(LEGEND_COLS.min(entries.len()).max(1)).max(1);
    let columns: Vec<Vec<(usize, &TagCount)>> = entries.chunks(per_column).map(|c| c.to_vec()).collect();
    let tallest = columns.iter().map(|c| c.iter().map(|(_, r)| height(r)).sum::<f64>()).fold(0.0, f64::max);
    (columns, tallest)
}

/// One line of the chart: its name, colour, dash pattern and value.
type Series = (&'static str, &'static str, &'static str, fn(&TagCount) -> usize);

/// The lines of the chart; the add-on crates have one only when there are any.
fn series(rows: &[TagCount]) -> Vec<Series> {
    let mut series: Vec<Series> = vec![("Code", CODE_COLOR, "", |r| r.code), ("Test code", TEST_COLOR, " stroke-dasharray=\"6 3\"", |r| r.test)];
    if rows.iter().any(|r| r.crate_code > 0) {
        series.push(("Add-on crates", CRATE_COLOR, " stroke-dasharray=\"2 3\"", |r| r.crate_code));
    }
    series
}

/// The legend at the top and the lines with their points.
fn series_svg(rows: &[TagCount], xs: &[f64], y: impl Fn(usize) -> f64) -> String {
    let series = series(rows);
    let mut out = String::new();
    // the other lines are dashed, for readers who do not tell the colours apart
    for (k, (label, color, dash, _)) in series.iter().enumerate() {
        let lx = PLOT_LEFT + 150.0 * k as f64;
        let _ = writeln!(out, "<line x1=\"{lx}\" y1=\"26\" x2=\"{}\" y2=\"26\" stroke=\"{color}\" stroke-width=\"2.5\"{dash}/>", lx + 28.0);
        let _ = writeln!(out, "<text x=\"{}\" y=\"30\">{label}</text>", lx + 34.0);
    }
    for (_, color, dash, value) in &series {
        let points: Vec<String> = rows.iter().zip(xs).map(|(r, x)| format!("{x:.1},{:.1}", y(value(r)))).collect();
        let _ = writeln!(out, "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2\"{dash} points=\"{}\"/>", points.join(" "));
        for (r, x) in rows.iter().zip(xs) {
            let radius = if r.is_release() { 3.5 } else { 2.0 };
            let _ = writeln!(out, "<circle cx=\"{x:.1}\" cy=\"{:.1}\" r=\"{radius}\" fill=\"{color}\"/>", y(value(r)));
        }
    }
    out
}

/// The size, the styles, the background, the grid of the values and the axes.
fn frame_svg(svg_h: f64, numbered: bool, step: usize, top: usize, y: impl Fn(usize) -> f64) -> String {
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {SVG_W} {svg_h}\" width=\"{SVG_W}\" height=\"{svg_h}\" role=\"img\" aria-label=\"Lines of code per tag\">\n<title>Lines of code per tag</title>\n");
    out += "<style>\ntext{font-family:sans-serif;font-size:12px;fill:#374151}.lbl{font-size:11px}.tip,.guide{visibility:hidden}.col:hover .tip,.col:hover .guide{visibility:visible}.tipbg{fill:#ffffff;stroke:#9ca3af}.tiphead{font-weight:bold;fill:#111827}\n</style>\n";
    if numbered {
        out += "<style>\n.mk{font-size:10px;font-weight:bold;text-anchor:middle;fill:#111827}.mkbg{fill:#ffffff;stroke:#111827;stroke-width:1.2}.mkline{stroke:#111827;stroke-width:1}\n</style>\n";
    }
    let _ = writeln!(out, "<rect width=\"{SVG_W}\" height=\"{svg_h}\" fill=\"#ffffff\"/>");
    for k in 0..=top / step {
        let (v, gy) = (k * step, y(k * step));
        let _ = writeln!(out, "<line x1=\"{PLOT_LEFT}\" y1=\"{gy:.1}\" x2=\"{PLOT_RIGHT}\" y2=\"{gy:.1}\" stroke=\"#e5e7eb\"/>");
        let _ = writeln!(out, "<text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\">{}</text>", PLOT_LEFT - 8.0, gy + 4.0, tick_label(v));
    }
    let _ = writeln!(out, "<line x1=\"{PLOT_LEFT}\" y1=\"{PLOT_BOTTOM}\" x2=\"{PLOT_RIGHT}\" y2=\"{PLOT_BOTTOM}\" stroke=\"#6b7280\"/>");
    let _ = writeln!(out, "<line x1=\"{PLOT_LEFT}\" y1=\"{PLOT_TOP}\" x2=\"{PLOT_LEFT}\" y2=\"{PLOT_BOTTOM}\" stroke=\"#6b7280\"/>");
    out
}

/// The dates below the axis, with a line through the plot at each midnight.
fn date_axis_svg(times: &[i64], offset: i64, first: f64, last: f64) -> String {
    let (Some(&t0), Some(&t1)) = (times.iter().min(), times.iter().max()) else { return String::new() };
    let mut out = String::new();
    for tick in ticks(t0, t1, offset, first, last) {
        if tick.grid {
            let _ = writeln!(out, "<line class=\"day\" x1=\"{0:.1}\" y1=\"{PLOT_TOP}\" x2=\"{0:.1}\" y2=\"{PLOT_BOTTOM}\" stroke=\"#e5e7eb\"/>", tick.x);
        }
        let _ = writeln!(out, "<text class=\"date\" font-size=\"11\" x=\"{:.1}\" y=\"{}\" text-anchor=\"middle\">{}</text>", tick.x, PLOT_BOTTOM + 15.0, tick.label);
    }
    out
}

/// The names of the releases that have room, below the dates.
fn release_labels_svg(rows: &[TagCount], xs: &[f64]) -> String {
    let releases: Vec<(&TagCount, f64)> = rows.iter().zip(xs).filter(|(r, _)| r.is_release()).map(|(r, &x)| (r, x)).collect();
    let major: Vec<(f64, bool)> = releases.iter().map(|(r, x)| (*x, version_key(&r.tag).is_some_and(|(_, _, patch, _)| patch == 0))).collect();
    let mut out = String::new();
    for ((r, x), _) in releases.into_iter().zip(labelled(&major)).filter(|(_, chosen)| *chosen) {
        let _ = writeln!(out, "<line x1=\"{x:.1}\" y1=\"{PLOT_BOTTOM}\" x2=\"{x:.1}\" y2=\"{}\" stroke=\"#6b7280\"/>", PLOT_BOTTOM + 4.0);
        let _ = writeln!(out, "<text class=\"lbl\" transform=\"translate({:.1},{}) rotate(-45)\" text-anchor=\"end\">{}</text>", x + 4.0, PLOT_BOTTOM + 32.0, xml_escape(&r.tag));
    }
    out
}

/// The numbered markers above the code line; all their lines first, so that none crosses a number.
fn markers_svg(rows: &[TagCount], xs: &[f64], y: impl Fn(usize) -> f64) -> String {
    let marked: Vec<(&TagCount, Point)> = rows.iter().zip(xs).filter(|(r, _)| !r.added.is_empty()).map(|(r, &x)| (r, (x, y(r.code)))).collect();
    let lines: Vec<(Point, Point)> = series(rows)
        .iter()
        .flat_map(|(_, _, _, value)| {
            let line: Vec<Point> = rows.iter().zip(xs).map(|(r, &x)| (x, y(value(r)))).collect();
            // each point for itself too, for a chart of one row
            line.iter().enumerate().map(|(i, &p)| (p, line.get(i + 1).copied().unwrap_or(p))).collect::<Vec<_>>()
        })
        .collect();
    let points: Vec<Point> = marked.iter().map(|(_, p)| *p).collect();
    let centres = marker_centres(&points, &lines);
    let (mut stems, mut discs) = (String::new(), String::new());
    for (number, (&(px, py), &(cx, cy))) in (1..).zip(points.iter().zip(&centres)) {
        let length = (cx - px).hypot(cy - py).max(MARK_R);
        let (ex, ey) = (cx - (cx - px) / length * MARK_R, cy - (cy - py) / length * MARK_R);
        let _ = writeln!(stems, "<line class=\"mkline\" x1=\"{px:.1}\" y1=\"{py:.1}\" x2=\"{ex:.1}\" y2=\"{ey:.1}\"/>");
        let r = marked[number - 1].0;
        let _ = writeln!(discs, "<g class=\"marker\">\n<title>{}</title>", xml_escape(&format!("{number}: {} · {}", r.tag, r.added.join(", "))));
        let _ = writeln!(discs, "<circle class=\"mkbg\" cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{MARK_R}\"/>");
        let _ = writeln!(discs, "<text class=\"mk\" x=\"{cx:.1}\" y=\"{:.1}\">{number}</text>\n</g>", cy + 3.5);
    }
    stems + &discs
}

/// A column per row with its popup, shown while the pointer is over it.
fn columns_svg(rows: &[TagCount], xs: &[f64]) -> String {
    let mut out = String::new();
    for ((r, &cx), (x0, x1)) in rows.iter().zip(xs).zip(columns(xs, PLOT_LEFT, PLOT_RIGHT)) {
        let tip_x = if cx > SVG_W / 2.0 { cx - 10.0 - TIP_W } else { cx + 10.0 };
        let tip_y = PLOT_TOP + 4.0;
        let mut lines = vec![format!("{} · {}", r.tag, moment_text(&r.time, &r.date)), format!("Code: {}", spaced(r.code)), format!("Test code: {}", spaced(r.test))];
        if r.crate_code + r.crate_test > 0 {
            lines.extend([format!("Crates code: {}", spaced(r.crate_code)), format!("Crates test code: {}", spaced(r.crate_test))]);
        }
        lines.extend(r.added.iter().map(|a| format!("+ {a}")));
        let tip_h = 14.0 + 16.0 * lines.len() as f64;
        let _ = writeln!(out, "<g class=\"col\">\n<title>{}</title>", xml_escape(&lines.join("\n")));
        let _ = writeln!(out, "<rect class=\"hit\" x=\"{x0:.2}\" y=\"{PLOT_TOP}\" width=\"{:.2}\" height=\"{}\" fill=\"transparent\" pointer-events=\"all\"/>", x1 - x0, SVG_H - PLOT_TOP);
        let _ = writeln!(out, "<line class=\"guide\" x1=\"{cx:.1}\" y1=\"{PLOT_TOP}\" x2=\"{cx:.1}\" y2=\"{PLOT_BOTTOM}\" stroke=\"#6b7280\" stroke-dasharray=\"2 2\"/>");
        let _ = writeln!(out, "<g class=\"tip\">");
        let _ = writeln!(out, "<rect class=\"tipbg\" x=\"{tip_x:.1}\" y=\"{tip_y}\" width=\"{TIP_W}\" height=\"{tip_h}\" rx=\"6\"/>");
        for (k, line) in lines.iter().enumerate() {
            let class = if k == 0 { " class=\"tiphead\"" } else { "" };
            let _ = writeln!(out, "<text{class} x=\"{:.1}\" y=\"{}\">{}</text>", tip_x + 10.0, tip_y + 19.0 + 16.0 * k as f64, xml_escape(line));
        }
        let _ = writeln!(out, "</g>\n</g>");
    }
    out
}

/// The list of the numbered markers below the plot.
fn legend_svg(columns: &[Vec<(usize, &TagCount)>]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "<text class=\"tiphead\" x=\"{LEGEND_LEFT}\" y=\"{}\">Added with a tag (the numbers are the markers on the code line)</text>", SVG_H + 6.0);
    let col_w = (SVG_W - 2.0 * LEGEND_LEFT) / LEGEND_COLS as f64;
    for (c, column) in columns.iter().enumerate() {
        let left = LEGEND_LEFT + col_w * c as f64;
        let mut top = SVG_H + 18.0;
        for (number, r) in column {
            let base = top + LEGEND_LINE - 2.0;
            let _ = writeln!(out, "<circle class=\"mkbg\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"{MARK_R}\"/>", left + MARK_R, base - 4.0);
            let _ = writeln!(out, "<text class=\"mk\" x=\"{:.1}\" y=\"{:.1}\">{number}</text>", left + MARK_R, base - 0.5);
            let _ = writeln!(out, "<text class=\"tiphead\" x=\"{:.1}\" y=\"{base:.1}\">{}</text>", left + 2.0 * MARK_R + 6.0, xml_escape(&r.tag));
            for (k, name) in r.added.iter().enumerate() {
                let _ = writeln!(out, "<text class=\"lbl\" x=\"{:.1}\" y=\"{:.1}\">{}</text>", left + 2.0 * MARK_R + 6.0, base + LEGEND_LINE * (k + 1) as f64, xml_escape(name));
            }
            top += LEGEND_LINE * (1 + r.added.len()) as f64 + 8.0;
        }
    }
    out
}

/// The chart of the tags as a self-contained SVG over a time axis: the distance between two points
/// is the time between them. Lines, a legend, a column per tag whose `:hover` shows a popup with
/// the tag, its time and its counts (a `<title>` says the same where CSS does not work).
fn svg(rows: &[TagCount]) -> String {
    // the tags with big features (DEV-129): numbered 1, 2, … in the order of the chart
    let numbered: Vec<(usize, &TagCount)> = (1..).zip(rows.iter().filter(|r| !r.added.is_empty())).collect();
    let (legend_cols, legend_tall) = legend_columns(&numbered);
    let svg_h = SVG_H + if numbered.is_empty() { 0.0 } else { 30.0 + legend_tall };
    let peak = rows.iter().map(|r| r.code.max(r.test).max(r.crate_code)).max().unwrap_or(0);
    let (step, top) = nice_scale(peak);
    let y = |v: usize| PLOT_BOTTOM - (PLOT_BOTTOM - PLOT_TOP) * v as f64 / top as f64;
    let (first, last) = (PLOT_LEFT + 16.0, PLOT_RIGHT - 16.0);
    let times: Vec<i64> = rows.iter().map(|r| row_seconds(&r.time, &r.date)).collect();
    let (t0, t1) = (times.iter().copied().min().unwrap_or(0), times.iter().copied().max().unwrap_or(0));
    let xs: Vec<f64> = times.iter().map(|&t| x_of(t, t0, t1, first, last)).collect();
    // the dates are those of the zone of the newest row
    let offset = times.iter().zip(rows).max_by_key(|(t, _)| **t).map_or(0, |(_, r)| iso_offset(&r.time));

    let mut out = frame_svg(svg_h, !numbered.is_empty(), step, top, y);
    out += &date_axis_svg(&times, offset, first, last);
    out += &series_svg(rows, &xs, y);
    out += &markers_svg(rows, &xs, y);
    out += &release_labels_svg(rows, &xs);
    out += &columns_svg(rows, &xs);
    if !numbered.is_empty() {
        out += &legend_svg(&legend_cols);
    }
    out + "</svg>\n"
}

/// The section "Lines of code per tag" of the report. `chart`: the SVG is written next to the
/// report (`--out`), so the report can link it.
fn history_section(h: &History, chart: bool) -> String {
    let mut out = String::from("## Lines of code per tag\n\n");
    if h.rows.is_empty() {
        out += "There are no tags yet, so there is no chart.\n";
    } else {
        if chart {
            let _ = write!(out, "[![Code and test code per tag]({SVG_NAME})]({SVG_NAME})\n\nThe picture opens the SVG file, where hovering a tag shows its counts. ");
        } else {
            let _ = write!(out, "The chart `{SVG_NAME}` and the counts `{TSV_NAME}` are written only with `--out`, next to the report. ");
        }
        out += "Code is the production code of `src/`, test code the unit tests in `src/` plus `tests/`, counted on the tree of each tag (releases `vX.Y.Z` and check tags `vX.Y.Z-rc.N`) and of each commit of `tools/loc-report/points.toml`; the add-on crates have a line of their own.";
        if h.rows.iter().any(|r| !r.added.is_empty()) {
            out += " The numbered markers on the code line, listed below the chart, name the big features that came with a tag (`tools/loc-report/milestones.toml`, DEV-129); the table has them in its last column.";
        }
        out += " The distance between two points of the chart is the time between them.\n\n";
        let missing = releases_without_milestones(&h.rows);
        if !missing.is_empty() {
            let named: Vec<String> = missing.iter().map(|(tag, percent)| format!("`{tag}` (+{percent} %)")).collect();
            let _ = writeln!(out, "Note: the production code of {} grew by 5 % or more since the previous release, and neither it nor a tag in between names a big feature or milestone. Add them to `{MILESTONES_REL}`.\n", named.join(", "));
        }
        out += "<details>\n<summary>Numbers per tag</summary>\n\n| Tag | Date | Code | Test code | Added |\n|---|---|---:|---:|---|\n";
        for r in h.rows.iter().rev() {
            let _ = writeln!(out, "| {} | {} | {} | {} | {} |", r.tag, r.date, r.code, r.test, r.added.join(", ").replace('|', "\\|"));
        }
        out += "\n</details>\n";
    }
    if !h.skipped.is_empty() {
        out += "\nThese tags and commits could not be counted and are left out:\n\n";
        for (tag, why) in &h.skipped {
            let _ = writeln!(out, "- `{tag}`: {why}");
        }
    }
    out
}

/// The section of the report and the files to write next to it (name, content): `None` for the
/// section when the history is left out. The counts are taken from `loc-history.tsv` next to the
/// report (`<root>/docs` without `--out`, where it is only read).
fn history_for(args: &Args) -> Result<(Option<String>, Files), String> {
    if args.no_history {
        return Ok((None, Vec::new()));
    }
    if !is_git_root(&args.root) {
        return Ok((Some(format!("## Lines of code per tag\n\nThe history per tag needs git, and {} is no git repository, so there is no chart.\n", args.root.display())), Vec::new()));
    }
    let dir = args.out.as_ref().map_or_else(|| args.root.join("docs"), |out| out.parent().unwrap_or(Path::new("")).to_path_buf());
    let cache = fs::read_to_string(dir.join(TSV_NAME)).ok().and_then(|text| parse_tsv(&text)).unwrap_or_default();
    let points = load_points(&args.root)?;
    let mut history = collect_history(&args.root, &cache, &points)?;
    apply_milestones(&mut history, load_milestones(&args.root)?)?;
    let repeats = load_repeats(&args.root)?;
    let mut kept = fs::read_to_string(dir.join(FEATURES_NAME)).ok().and_then(|text| parse_features_tsv(&text, &repeats)).unwrap_or_default();
    let (_, not_counted) = count_missing(&args.root, &history.rows, &points, &repeats, &mut kept)?;
    let list = load_feature_list(&args.root)?;
    let section = history_section(&history, args.out.is_some()) + &features_section(&history.rows, &kept, &list, &repeats, &not_counted);
    let mut files = Vec::new();
    if args.out.is_some() {
        files.push((TSV_NAME, tsv_text(&history.rows)));
        if !history.rows.is_empty() {
            files.push((SVG_NAME, svg(&history.rows)));
        }
        if !kept.is_empty() {
            files.push((FEATURES_NAME, features_tsv(&kept, &repeats)));
        }
    }
    Ok((Some(section), files))
}

// ---- the program ----

#[derive(Debug, PartialEq)]
struct Args {
    root: PathBuf,
    config: PathBuf,
    out: Option<PathBuf>,
    /// Leave the chart per tag out (DEV-046).
    no_history: bool,
}

fn parse_args(args: &[String], default_root: &Path) -> Result<Args, String> {
    let (mut root, mut config, mut out, mut no_history) = (None, None, None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let slot = match arg.as_str() {
            "--no-history" => {
                no_history = true;
                continue;
            }
            "--root" => &mut root,
            "--config" => &mut config,
            "--out" => &mut out,
            _ => return Err(format!("unknown argument `{arg}`\n{USAGE}")),
        };
        *slot = Some(PathBuf::from(it.next().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))?));
    }
    let root = root.unwrap_or_else(|| default_root.to_path_buf());
    let config = config.unwrap_or_else(|| root.join("tools/loc-report/featuresets.toml"));
    Ok(Args { root, config, out, no_history })
}

/// The files that go next to the report: name and content.
type Files = Vec<(&'static str, String)>;

/// The report and the files that go next to it.
struct Generated {
    report: String,
    files: Files,
}

fn generate(args: &Args) -> Result<Generated, String> {
    let text = fs::read_to_string(&args.config).map_err(|e| format!("cannot read the config {}: {e}", args.config.display()))?;
    let config: Config = toml::from_str(&text).map_err(|e| format!("the config {} is wrong: {e}", args.config.display()))?;
    let mut report = build_report(scan_src(&args.root)?, scan_integration(&args.root)?, scan_tooling(&args.root)?, &config, git_commit(&args.root))?;
    let (history, files) = history_for(args)?;
    report.history = history;
    report.crates = by_size(scan_crates(&args.root)?);
    Ok(Generated { report: render(&report), files })
}

fn execute(args: &[String], default_root: &Path) -> Result<(), String> {
    let args = parse_args(args, default_root)?;
    let generated = generate(&args)?;
    match &args.out {
        Some(path) => {
            fs::write(path, generated.report).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            for (name, text) in &generated.files {
                write_if_changed(&path.with_file_name(name), text)?;
            }
            Ok(())
        }
        None => {
            print!("{}", generated.report);
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match execute(&args, Path::new(env!("CARGO_MANIFEST_DIR"))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("loc_report: {message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A temporary folder with files, removed when dropped.
    pub(super) struct Tmp(pub(super) PathBuf);

    impl Tmp {
        pub(super) fn new(files: &[(&str, &str)]) -> Tmp {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("loc_report_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let tmp = Tmp(dir);
            for (rel, text) in files {
                let path = tmp.0.join(rel);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            tmp
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn counts(text: &str) -> Counts {
        analyze(text, false).0
    }

    fn c(blank: usize, comment: usize, prod: usize, test: usize) -> Counts {
        Counts { blank, comment, prod, test }
    }

    // spec: DEV-044
    #[test]
    fn dev_044_strings_hold_code_even_with_comment_markers_and_braces() {
        let text = "let a = \"// not a comment { \";\nlet b = \"say \\\"hi\\\" /* no\";\nlet c = b\"//\";\n";
        assert_eq!(counts(text), c(0, 0, 3, 0));
        let lexed = lex(text);
        assert!(lexed.lines.iter().take(3).all(|l| l.code && !l.comment));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_raw_strings_end_at_their_hashes() {
        let text = "let a = r\"no // here\";\nlet b = r##\"a \"# still // inside\n\n  /* open\n\"##;\nlet c = br#\"x\"#;\n// done\n";
        // The blank-looking line inside the string is code; the line after the string is code.
        assert_eq!(counts(text), c(0, 1, 6, 0));
        let r#type = 1; // a raw identifier is no raw string
        assert_eq!(counts("let r#type = 1;\n"), c(0, 0, 1, 0));
        assert_eq!(r#type, 1);
    }

    // spec: DEV-044
    #[test]
    fn dev_044_block_comments_nest_and_count_every_line_as_comment() {
        let text = "/* a\n  /* nested */ still comment\n\n*/ let x = 1;\n/* one line */\nfn f() {} /* trailing */\n";
        // Lines: comment, comment, blank, code (`*/ let`), comment, code.
        assert_eq!(counts(text), c(1, 3, 2, 0));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_line_with_code_and_a_trailing_comment_is_code() {
        let text = "// header\n\n//! inner doc\n/// doc\nlet x = 1; // why\n  \nlet y = 2; /* b */\n";
        assert_eq!(counts(text), c(2, 3, 2, 0));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_char_is_told_from_a_lifetime() {
        let text = "fn f<'a>(x: &'a str) -> &'static str { let q = '\"'; let n = '\\n'; let e = '\\''; let u = '\\u{1F600}'; let z = 'é'; let a = 'a'; \"{\" }\n// c\n";
        assert_eq!(counts(text), c(0, 1, 1, 0));
        // A quote in a char does not open a string that would swallow the comment line.
        let lexed = lex("let q = '\"';\n// still a comment\n");
        assert!(!lexed.lines[1].code && lexed.lines[1].comment);
        // An escaped backslash ends its char at the next quote, not one later.
        let lexed = lex("let b = '\\\\'; let s = \"x\";\n// c\n");
        assert!(lexed.lines[0].code && !lexed.lines[1].code && lexed.lines[1].comment);
        assert_eq!(lexed.tokens.iter().filter(|t| matches!(t.kind, Tk::Str(_))).count(), 1);
        // A lifetime does not open a char that would swallow the next line.
        let lexed = lex("fn f<'a>() {}\nlet s = \"x\"; // end\n");
        assert!(lexed.lines[0].code && lexed.lines[1].code);
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_cfg_test_module_in_a_production_file_is_test_code() {
        let text = "fn prod() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    // a note\n\n    #[test]\n    fn t() { assert!(\"}\".len() == 1); }\n}\n\nfn prod2() {}\n";
        // Test: attribute, mod line, use, t's attribute, fn, closing brace = 6 code lines; the
        // comment and the blank line inside count as comment and blank.
        assert_eq!(counts(text), c(3, 1, 2, 6));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_cfg_test_items_of_every_kind_end_where_the_item_ends() {
        let text = "\
#[cfg(test)]
use std::fmt::{self,
    Debug};
fn p1() {}
#[cfg(test)]
fn helper() -> Vec<(u8, u8)> {
    let s = \"}}\"; // }
    let c = '}';
    vec![]
}
fn p2() {}
#[cfg(test)]
#[derive(Debug)]
struct S;
fn p3() {}
#[cfg(test)]
impl X {
    fn a() {}
}
const P4: u8 = 1;
#[cfg(test)]
const T: S = S { a: 1 };
fn p5() {}
struct W {
    keep: u8,
    #[cfg(test)]
    pub(crate) fake: Option<u64>,
    also: u8,
}
enum E {
    A,
    #[cfg(test)]
    Gate(std::sync::mpsc::Receiver<()>),
    B,
}
";
        let ranges = test_ranges(&lex(text).tokens);
        assert_eq!(ranges, [(0, 2), (4, 9), (11, 13), (15, 18), (20, 21), (25, 26), (31, 32)]);
        let (n, _) = analyze(text, false);
        assert_eq!((n.test, n.prod), (3 + 6 + 3 + 4 + 2 + 2 + 2, 13));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_cfg_all_test_is_test_code_but_any_and_not_are_production() {
        let text = "#[cfg(all(test, unix))]\nfn a() {}\n#[cfg(any(test, target_os = \"macos\"))]\nfn b() {}\n#[cfg(not(test))]\nfn c() {}\n#[cfg(feature = \"bench\")]\nfn d() {}\n#[cfg(all(unix, windows))]\nfn e() {}\n#[cfg(all(test, feature = \"x\"))]\nfn f() {}\n";
        assert_eq!(counts(text), c(0, 0, 8, 4));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_an_inner_cfg_test_makes_the_whole_file_test_code() {
        assert_eq!(counts("#![cfg(test)]\nfn a() {}\n"), c(0, 0, 0, 2));
        assert_eq!(analyze("fn a() {}\n// c\n\n", true).0, c(1, 1, 0, 1));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_mod_declarations_keep_their_attributes() {
        let text = "#[cfg(test)]\nmod a;\npub mod b;\n#[cfg(test)]\n#[path = \"x.rs\"]\npub(crate) mod c;\n#[cfg(all(test, unix))]\nmod d;\n#[cfg(feature = \"bench\")]\nmod e;\nmod inline { mod hidden; }\n#[cfg(test)]\nmod t { mod deep; mod g { mod deeper; } }\nmod f {\n}\nfn g() { }\nmod h;\n";
        let decl = |name: &str, cfg_test: bool, path: Option<&str>, inline: &[&str]| ModDecl { name: name.into(), cfg_test, path: path.map(Into::into), inline: inline.iter().map(|s| s.to_string()).collect() };
        assert_eq!(
            mod_decls(&lex(text).tokens),
            [
                decl("a", true, None, &[]),
                decl("b", false, None, &[]),
                decl("c", true, Some("x.rs"), &[]),
                decl("d", true, None, &[]),
                decl("e", false, None, &[]),
                decl("hidden", false, None, &["inline"]),
                decl("deep", true, None, &["t"]),
                decl("deeper", true, None, &["t", "g"]),
                decl("h", false, None, &[])
            ]
        );
    }

    fn src_tree() -> Tmp {
        Tmp::new(&[
            ("src/main.rs", "mod alpha;\n#[cfg(test)]\nmod alpha_ui_tests;\nmod beta;\n#[cfg(test)]\nmod support;\n#[cfg(test)]\nmod orphan_tests;\nfn main() {}\n"),
            ("src/alpha.rs", "mod inner;\n#[cfg(test)]\n#[path = \"alpha_check.rs\"]\nmod check;\nfn a() {}\n"),
            ("src/alpha/inner.rs", "fn i() {}\n"),
            ("src/alpha_check.rs", "mod deeper;\nfn c() {}\n"),
            ("src/deeper.rs", "fn never() {}\n"),
            ("src/alpha_ui_tests.rs", "fn t1() {}\nfn t2() {}\n"),
            ("src/beta/mod.rs", "mod sub;\nfn b() {}\n"),
            ("src/beta/sub.rs", "fn s() {}\n\n// c\n"),
            ("src/support.rs", "fn s() {}\n"),
            ("src/orphan_tests.rs", "fn o() {}\n"),
            ("src/stray.rs", "fn stray() {}\n"),
            ("src/testdata/data.md", "not rust\n"),
        ])
    }

    // spec: DEV-044
    #[test]
    fn dev_044_the_module_tree_is_followed_through_folders_and_path_attributes() {
        let tmp = src_tree();
        let scan = scan_src(&tmp.0).unwrap();
        let stats = |f: &str| scan.features[f];
        // main.rs is its own feature.
        assert_eq!((stats("main").files, stats("main").prod, stats("main").test), (1, 3, 6));
        // alpha: alpha.rs, alpha/inner.rs, the test module alpha_check.rs by #[path] (relative to
        // src/, the folder of the declaring file) and its alpha_ui_tests; src/deeper.rs is looked
        // for below alpha_check's folder, as the file is mod.rs-like, so it is reached too.
        let alpha = stats("alpha");
        assert_eq!(alpha.files, 5);
        // alpha.rs: `mod inner;` (1), the #[cfg(test)] #[path] mod check; (3 test), fn a (1);
        // inner 1; alpha_check 2 test; deeper 1 test; alpha_ui_tests 2 test.
        assert_eq!((alpha.prod, alpha.test), (3, 8));
        assert_eq!(stats("beta").files, 2);
        assert_eq!(scan.unreached, ["src/stray.rs"]);
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_missing_module_file_is_an_error() {
        let tmp = Tmp::new(&[("src/main.rs", "mod gone;\n")]);
        let err = scan_src(&tmp.0).unwrap_err();
        assert!(err.contains("`mod gone;`") && err.contains("src/gone.rs") && err.contains("src/gone/mod.rs"), "{err}");
        let tmp = Tmp::new(&[("src/main.rs", "#[path = \"nope.rs\"]\nmod gone;\n")]);
        assert!(scan_src(&tmp.0).unwrap_err().contains("nope.rs"));
        let tmp = Tmp::new(&[]);
        assert!(scan_src(&tmp.0).unwrap_err().contains("src/main.rs"));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_file_declared_inside_an_inline_module_is_found_below_its_folder_and_is_test_code_there() {
        let tmp = Tmp::new(&[("src/main.rs", "mod ui;\nfn main() {}\n"), ("src/ui.rs", "fn u() {}\n#[cfg(test)]\nmod tests {\n    mod drag_tests;\n}\n"), ("src/ui/tests/drag_tests.rs", "fn d() {}\n")]);
        let scan = scan_src(&tmp.0).unwrap();
        assert!(scan.unreached.is_empty(), "{:?}", scan.unreached);
        let ui = scan.features["ui"];
        assert_eq!(ui.files, 2, "the file below ui/tests/ is found");
        assert!(ui.test > 0 && ui.prod > 0, "{ui:?}: the line of that file is test code");
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_tests_module_belongs_to_the_longest_module_that_is_a_prefix_of_its_name() {
        let decl = |name: &str, cfg_test: bool| ModDecl { name: name.into(), cfg_test, path: None, inline: vec![] };
        let top = [
            decl("fold", false),
            decl("fold_ui", false),
            decl("fold_ui_tests", true),
            decl("heading_levels", false),
            decl("heading_levels_ui_tests", true),
            decl("dataflow", true),
            decl("dataflow_tests", true),
            decl("cursor_style", false),
            decl("cursor_ui_tests", true),
            decl("ui_test_support", true),
            decl("utf8_tests", true),
            decl("markdown", false),
        ];
        let of = |name: &str| owner(top.iter().find(|d| d.name == name).unwrap(), &top);
        assert_eq!(of("fold_ui_tests"), "fold_ui");
        assert_eq!(of("heading_levels_ui_tests"), "heading_levels");
        assert_eq!(of("fold"), "fold", "a production module is its own feature");
        assert_eq!(of("dataflow"), SHARED, "a test module without `_tests`");
        assert_eq!(of("dataflow_tests"), SHARED, "its owner exists only for tests");
        assert_eq!(of("cursor_ui_tests"), SHARED, "`cursor_ui` and `cursor` are no modules; `cursor_style` is no prefix");
        assert_eq!(of("ui_test_support"), SHARED);
        assert_eq!(of("utf8_tests"), SHARED);
    }

    // spec: DEV-044
    #[test]
    fn dev_044_test_modules_go_to_their_feature_or_to_shared_test_support() {
        let tmp = src_tree();
        let scan = scan_src(&tmp.0).unwrap();
        assert_eq!(scan.features.keys().collect::<Vec<_>>(), ["alpha", "beta", "main"]);
        assert_eq!(scan.shared.keys().collect::<Vec<_>>(), ["orphan_tests", "support"]);
        assert_eq!(scan.shared["support"], Stats { files: 1, prod: 0, test: 1, comments: 0, blank: 0 });
    }

    fn stats(files: usize, prod: usize, test: usize, comments: usize, blank: usize) -> Stats {
        Stats { files, prod, test, comments, blank }
    }

    fn config(toml: &str) -> Config {
        toml::from_str(toml).unwrap()
    }

    fn scan(features: &[(&str, Stats)]) -> SrcScan {
        SrcScan { features: features.iter().map(|(n, s)| (n.to_string(), *s)).collect(), ..SrcScan::default() }
    }

    fn report(scan: SrcScan, toml: &str) -> Result<Report, String> {
        build_report(scan, BTreeMap::new(), BTreeMap::new(), &config(toml), None)
    }

    // spec: DEV-044
    #[test]
    fn dev_044_an_unknown_or_doubly_listed_feature_is_an_error() {
        let s = || scan(&[("mail", stats(1, 10, 0, 0, 0)), ("secret", stats(1, 5, 5, 0, 0))]);
        let err = report(s(), "[[set]]\nname = \"Mail\"\nfeatures = [\"mail\", \"nope\"]\n").unwrap_err();
        assert!(err.contains("`nope`") && err.contains("`Mail`"), "{err}");
        let err = report(s(), "[[set]]\nname = \"A\"\nfeatures = [\"mail\"]\n[[set]]\nname = \"B\"\nfeatures = [\"secret\", \"mail\"]\n").unwrap_err();
        assert!(err.contains("`mail`") && err.contains("`A`") && err.contains("`B`"), "{err}");
        let err = report(s(), "[[set]]\nname = \"A\"\nfeatures = [\"mail\", \"mail\"]\n").unwrap_err();
        assert!(err.contains("`mail`") && err.contains("twice"), "{err}");
        let mut with_shared = s();
        with_shared.shared.insert("ui_test_support".into(), stats(1, 0, 3, 0, 0));
        assert!(report(with_shared, "[[set]]\nname = \"A\"\nfeatures = [\"ui_test_support\"]\n").is_err(), "shared test support is no feature");
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_feature_no_set_lists_goes_to_other() {
        let r = report(scan(&[("mail", stats(1, 10, 0, 0, 0)), ("zeta", stats(1, 3, 0, 0, 0)), ("alpha", stats(1, 3, 0, 0, 0))]), "[[set]]\nname = \"Mail\"\nfeatures = [\"mail\"]\n").unwrap();
        assert_eq!(r.other.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["alpha", "zeta"]);
        let text = render(&r);
        assert!(text.contains("\n## Other\n") && text.contains("`alpha`, `zeta`") && text.contains("| Other | 2 | 6 |"), "{text}");
        let r = report(scan(&[("mail", stats(1, 10, 0, 0, 0))]), "[[set]]\nname = \"Mail\"\nfeatures = [\"mail\"]\n").unwrap();
        assert!(r.other.is_empty() && !render(&r).contains("## Other"));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_set_totals_are_the_sum_of_their_features_and_everything_is_ordered_by_size() {
        let r = report(
            scan(&[("a", stats(2, 10, 5, 3, 1)), ("b", stats(1, 40, 0, 0, 2)), ("c", stats(3, 1, 1, 1, 1)), ("d", stats(1, 15, 0, 0, 0)), ("e", stats(1, 15, 0, 0, 0))]),
            "[[set]]\nname = \"Small\"\nfeatures = [\"c\"]\n[[set]]\nname = \"Big\"\nfeatures = [\"a\", \"b\", \"e\", \"d\"]\n",
        )
        .unwrap();
        assert_eq!(r.sets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Big", "Small"]);
        let big = &r.sets[0];
        assert_eq!(big.features.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["b", "a", "d", "e"], "size, then name");
        assert_eq!(big.total, sum(big.features.iter().map(|(_, s)| s)));
        assert_eq!(big.total, stats(5, 80, 5, 3, 3));
    }

    fn fixed() -> Report {
        Report {
            commit: Some("abc1234".into()),
            sets: vec![
                SetRow { name: "Mail".into(), features: vec![("mail".into(), stats(3, 80, 20, 10, 5)), ("secret".into(), stats(1, 10, 0, 0, 0))], total: stats(4, 90, 20, 10, 5) },
                SetRow { name: "Empty".into(), features: vec![], total: Stats::default() },
            ],
            other: vec![],
            shared: vec![("ui_test_support".into(), stats(1, 0, 30, 2, 3))],
            integration: vec![("cli_start".into(), stats(1, 0, 40, 4, 6))],
            tooling: vec![("scripts".into(), stats(2, 25, 0, 5, 5))],
            unreached: vec!["src/stray.rs".into()],
            crates: vec![],
            history: None,
        }
    }

    // spec: DEV-044
    #[test]
    fn dev_044_the_report_is_rendered_as_markdown_tables() {
        let text = render(&fixed());
        let lines: Vec<&str> = text.lines().collect();
        let has = |l: &str| assert!(lines.contains(&l), "missing line {l:?} in\n{text}");
        has("# Lines of code");
        assert!(lines[2].contains("at commit `abc1234`"), "{}", lines[2]);
        // Summary: prod 90, unit test 20 + 30, integration 40, shell 25, comments 10+2+4+5, blank 5+3+6+5.
        has("| Production code | 90 |");
        has("| Test code (unit tests, in `src/`) | 50 |");
        has("| Integration tests (`tests/`) | 40 |");
        has("| Tooling (shell scripts) | 25 |");
        has("| Comments | 21 |");
        has("| Blank lines | 19 |");
        has("| **Total lines** | **245** |");
        has("| Test share (unit and integration tests ÷ all Rust code) | 50% |");
        has("| Featureset | Files | Production | Tests | Comments | Blank | Total | Test share |");
        has("|---|---:|---:|---:|---:|---:|---:|---:|");
        has("| Mail | 4 | 90 | 20 | 10 | 5 | 125 | 18% |");
        has("| Empty | 0 | 0 | 0 | 0 | 0 | 0 | – |");
        has("| Shared test support | 1 | 0 | 30 | 2 | 3 | 35 | 100% |");
        has("| **Total** | **5** | **90** | **50** | **12** | **8** | **160** | **36%** |");
        has("### Mail");
        has("| mail | 3 | 80 | 20 | 10 | 5 | 115 | 20% |");
        has("| secret | 1 | 10 | 0 | 0 | 0 | 10 | 0% |");
        has("| **Total** | **4** | **90** | **20** | **10** | **5** | **125** | **18%** |");
        has("## Shared test support");
        has("| ui_test_support | 1 | 0 | 30 | 2 | 3 | 35 | 100% |");
        has("| Test | Files | Code | Comments | Blank | Total |");
        has("| cli_start | 1 | 40 | 4 | 6 | 50 |");
        has("| scripts | 2 | 25 | 5 | 5 | 35 |");
        has("| **Total** | **2** | **25** | **5** | **5** | **35** |");
        has("## Not reached from main.rs");
        has("- `src/stray.rs`");
        assert!(!text.contains("## Other"));
        assert_eq!(render(&fixed()), text, "the same data gives the same text");
        let mut no_commit = fixed();
        no_commit.commit = None;
        assert!(!render(&no_commit).contains("at commit"));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_a_test_share_is_rounded_and_a_dash_without_code() {
        assert_eq!(percent(1, 3), "33%");
        assert_eq!(percent(2, 3), "67%");
        assert_eq!(percent(0, 5), "0%");
        assert_eq!(percent(5, 5), "100%");
        assert_eq!(percent(0, 0), "–");
    }

    // spec: DEV-044
    #[test]
    fn dev_044_shell_scripts_count_hash_lines_as_comments_but_not_the_shebang() {
        assert_eq!(analyze_shell("#!/bin/sh\n# note\n\nls # trailing\n  # indented\n"), c(1, 2, 2, 0));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_integration_tests_and_scripts_are_grouped() {
        let tmp = Tmp::new(&[
            ("tests/x.rs", "#[test]\nfn a() {}\n// c\n"),
            ("tests/x/helper.rs", "fn h() {}\n\n"),
            ("tests/y.rs", "fn y() {}\n"),
            ("tests/mail-env/run.sh", "#!/bin/sh\nls\n"),
            ("scripts/a.sh", "#!/bin/sh\n# c\n"),
            (".forgejo/scripts/b.sh", "echo\n"),
            ("tools/loc-report/t.sh", "echo\n"),
            ("scripts/readme.md", "x"),
        ]);
        let integration = scan_integration(&tmp.0).unwrap();
        assert_eq!(integration.keys().collect::<Vec<_>>(), ["x", "y"]);
        assert_eq!(integration["x"], stats(2, 0, 3, 1, 1), "tests/x.rs and tests/x/ are one row");
        let tooling = scan_tooling(&tmp.0).unwrap();
        assert_eq!(tooling.keys().collect::<Vec<_>>(), [".forgejo/scripts", "scripts", "tests/mail-env", "tools/loc-report"]);
        assert_eq!(tooling["scripts"], stats(1, 1, 0, 1, 0));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_the_arguments_are_read_and_a_wrong_one_is_named() {
        let args = |a: &[&str]| parse_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>(), Path::new("/r"));
        assert_eq!(args(&[]).unwrap(), Args { root: "/r".into(), config: "/r/tools/loc-report/featuresets.toml".into(), out: None, no_history: false });
        assert_eq!(args(&["--root", "/x", "--out", "o.md", "--no-history"]).unwrap(), Args { root: "/x".into(), config: "/x/tools/loc-report/featuresets.toml".into(), out: Some("o.md".into()), no_history: true });
        assert_eq!(args(&["--config", "c.toml"]).unwrap().config, Path::new("c.toml"));
        assert!(args(&["--bogus"]).unwrap_err().contains("unknown argument `--bogus`"));
        assert!(args(&["--root"]).unwrap_err().contains("--root needs a value"));
    }

    // spec: DEV-044
    #[test]
    fn dev_044_the_program_writes_the_report_or_names_the_problem() {
        let tmp = Tmp::new(&[
            ("src/main.rs", "mod a;\nfn main() {}\n"),
            ("src/a.rs", "fn a() {}\n#[cfg(test)]\nmod tests {\n}\n"),
            ("cfg.toml", "[[set]]\nname = \"All\"\nfeatures = [\"a\", \"main\"]\n"),
            ("bad.toml", "[[set]]\nname = \"All\"\nfeatures = [\"a\"]\nextra = 1\n"),
        ]);
        let run = |extra: &[&str]| {
            let mut args: Vec<String> = ["--root", tmp.0.to_str().unwrap()].map(String::from).to_vec();
            args.extend(extra.iter().map(|s| s.to_string()));
            execute(&args, Path::new("/unused"))
        };
        let out = tmp.0.join("out.md");
        run(&["--config", tmp.0.join("cfg.toml").to_str().unwrap(), "--out", out.to_str().unwrap()]).unwrap();
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("# Lines of code") && text.contains("| All | 2 |") && !text.contains("## Other"), "{text}");
        assert!(run(&["--config", "/nonexistent/cfg.toml"]).unwrap_err().contains("cannot read the config"));
        assert!(run(&["--config", tmp.0.join("bad.toml").to_str().unwrap()]).unwrap_err().contains("is wrong"));
        assert!(run(&["--config", tmp.0.join("cfg.toml").to_str().unwrap(), "--out", "/nonexistent/o.md"]).unwrap_err().contains("cannot write"));
        assert_eq!(git_commit(Path::new("/nonexistent")), None);
    }

    // spec: DEV-044
    #[test]
    fn dev_044_the_report_of_this_repository_is_complete() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        // the history of the tags has tests of its own (dev_046_…): counting 40 trees is slow in a debug build
        let args = parse_args(&["--no-history".to_string()], root).unwrap();
        let text = generate(&args).expect("the committed config fits the code").report;
        assert!(!text.contains("## Other"), "a feature is in no set of tools/loc-report/featuresets.toml:\n{text}");
        assert!(!text.contains("## Not reached"), "a file of src/ is declared by no module:\n{text}");
        let scan = scan_src(root).unwrap();
        let main = fs::read_to_string(root.join("src/main.rs")).unwrap();
        let (_, top) = analyze(&main, false);
        let production: Vec<&ModDecl> = top.iter().filter(|d| !d.cfg_test).collect();
        assert!(production.len() > 90, "the modules of main.rs are found ({})", production.len());
        for decl in production {
            assert!(scan.features.contains_key(&decl.name), "{} is no feature", decl.name);
            assert!(text.contains(&format!("| {} |", decl.name)), "{} is not in the report", decl.name);
        }
        let all = sum(scan.features.values().chain(scan.shared.values()));
        assert!(all.prod > 50_000 && all.test > 50_000 && all.comments > 0 && all.blank > 0, "{all:?}");
        let sets = build_report(scan, scan_integration(root).unwrap(), scan_tooling(root).unwrap(), &toml::from_str(&fs::read_to_string(&args.config).unwrap()).unwrap(), None).unwrap();
        assert!(sets.sets.len() >= 8 && sets.integration.len() > 10 && !sets.tooling.is_empty());
    }

    // ---- DEV-046: the lines of code per tag ----

    /// Runs git in `dir` with a fixed identity and date, whatever the machine's configuration.
    pub(super) fn git_at(dir: &Path, date: &str, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", "-c", "init.defaultBranch=main"])
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "T")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "T")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .env_remove("GIT_DIR")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn commit(dir: &Path, date: &str, files: &[(&str, &str)]) {
        for (rel, text) in files {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        git_at(dir, date, &["add", "-A"]);
        git_at(dir, date, &["commit", "-q", "-m", "c"]);
    }

    const MAIN_B: &str = "mod a;\nfn main() {}\n";
    const A_RS: &str = "pub fn a() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
    const T_RS: &str = "#[test]\nfn x() {}\n// c\n\n";

    /// A repository with a tag without `src/` (`v0.0.1`), a lightweight check tag, an annotated
    /// release whose tagger date is later than its commit's, a second check tag and a tag that is no
    /// `v*` tag.
    fn tagged_repo() -> Tmp {
        let tmp = Tmp::new(&[]);
        let d = &tmp.0;
        fs::create_dir_all(d).unwrap();
        git_at(d, "2025-12-01T12:00:00Z", &["init", "-q"]);
        commit(d, "2025-12-01T12:00:00Z", &[("README.md", "x\n")]);
        git_at(d, "2025-12-01T12:00:00Z", &["tag", "v0.0.1"]);
        commit(d, "2026-01-01T12:00:00Z", &[("src/main.rs", "fn main() {}\n")]);
        git_at(d, "2026-01-01T12:00:00Z", &["tag", "v0.1.0-rc.1"]);
        commit(d, "2026-01-15T12:00:00Z", &[("src/main.rs", MAIN_B), ("src/a.rs", A_RS), ("tests/t.rs", T_RS)]);
        git_at(d, "2026-02-01T12:00:00Z", &["tag", "-a", "-m", "release", "v0.1.0"]);
        git_at(d, "2026-02-01T12:00:00Z", &["tag", "nightly"]);
        commit(d, "2026-03-01T12:00:00Z", &[("src/main.rs", "mod a;\nfn main() {}\nfn extra() {}\n")]);
        git_at(d, "2026-03-01T12:00:00Z", &["tag", "v0.2.0-rc.1"]);
        tmp
    }

    fn row(tag: &str, date: &str, code: usize, test: usize) -> TagCount {
        TagCount { tag: tag.into(), date: date.into(), time: String::new(), code, test, crate_code: 0, crate_test: 0, added: Vec::new() }
    }

    /// A row of `tagged_repo` as git gives it: its time is noon UTC of its date.
    fn timed(tag: &str, date: &str, code: usize, test: usize) -> TagCount {
        TagCount { time: format!("{date}T12:00:00Z"), ..row(tag, date, code, test) }
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_tags_are_counted_from_their_trees_in_the_order_of_their_dates() {
        let repo = tagged_repo();
        assert!(is_git_root(&repo.0));
        assert!(!is_git_root(&repo.0.join("src")), "a subfolder is not the root");
        assert_eq!(
            list_tags(&repo.0).unwrap().into_iter().map(|(t, d, _)| (t, d)).collect::<Vec<_>>(),
            [("v0.0.1", "2025-12-01"), ("v0.1.0-rc.1", "2026-01-01"), ("v0.1.0", "2026-02-01"), ("v0.2.0-rc.1", "2026-03-01")].map(|(t, d)| (t.to_string(), d.to_string())),
            "the tagger date of an annotated tag, the commit date of a lightweight one, no tag that is not v*"
        );
        let h = collect_history(&repo.0, &[], &[]).unwrap();
        // v0.1.0: main.rs 2 + a.rs 1 = 3 code; a.rs 5 + tests/t.rs 2 = 7 test code
        assert_eq!(h.rows, [timed("v0.1.0-rc.1", "2026-01-01", 1, 0), timed("v0.1.0", "2026-02-01", 3, 7), timed("v0.2.0-rc.1", "2026-03-01", 4, 7)]);
        assert_eq!(h.skipped.len(), 1);
        assert!(h.skipped[0].0 == "v0.0.1" && h.skipped[0].1.contains("no src/"), "{:?}", h.skipped);
        let gone = {
            let dir = TempDir::new().unwrap();
            assert!(dir.0.is_dir());
            dir.0.clone()
        };
        assert!(!gone.exists(), "the temporary folder is removed");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_a_tag_with_a_missing_module_file_is_skipped() {
        let repo = Tmp::new(&[]);
        let d = &repo.0;
        fs::create_dir_all(d).unwrap();
        git_at(d, "2026-01-01T12:00:00Z", &["init", "-q"]);
        commit(d, "2026-01-01T12:00:00Z", &[("src/main.rs", "mod gone;\n")]);
        git_at(d, "2026-01-01T12:00:00Z", &["tag", "v1.0.0"]);
        let h = collect_history(d, &[], &[]).unwrap();
        assert!(h.rows.is_empty());
        assert!(h.skipped[0].1.contains("mod gone;"), "{:?}", h.skipped);
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_counts_are_kept_in_a_tsv_and_a_cached_tag_is_not_counted_again() {
        let rows = [row("v0.1.0", "2026-02-01", 3, 7), row("v0.2.0-rc.1", "2026-03-01", 4, 7)];
        let text = tsv_text(&rows);
        assert_eq!(text, "# loc-history rules=2\ntag\tdate\ttime\tcode\ttest\tcrates_code\tcrates_test\nv0.1.0\t2026-02-01\t\t3\t7\t0\t0\nv0.2.0-rc.1\t2026-03-01\t\t4\t7\t0\t0\n");
        assert_eq!(parse_tsv(&text).unwrap(), rows);
        assert_eq!(parse_tsv(&text.replace("rules=2", "rules=1")), None, "other rules: all is counted again");
        assert_eq!(parse_tsv("tag\tdate\tcode\ttest\tcrates_code\tcrates_test\n"), None);
        assert_eq!(parse_tsv("# loc-history rules=2\ntag\tdate\tcode\ttest\tcrates_code\tcrates_test\nv1\t2026-01-01\tx\t1\t0\t0\n"), None);
        assert_eq!(parse_tsv("# loc-history rules=2\ntag\tdate\tcode\ttest\tcrates_code\tcrates_test\nv1\t2026-01-01\t1\n"), None);
        let repo = tagged_repo();
        let wrong = [row("v0.1.0", "2026-02-01", 999, 888)];
        let h = collect_history(&repo.0, &wrong, &[]).unwrap();
        assert_eq!(h.rows[1], timed("v0.1.0", "2026-02-01", 999, 888), "a cached tag keeps its numbers and gets its time");
        assert_eq!(h.rows[2], timed("v0.2.0-rc.1", "2026-03-01", 4, 7), "a tag that is not cached is counted");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_distances_are_proportional_to_the_time_between() {
        // the break: in svg, place the rows by their number: `first + (last - first) * i as f64 / 2.0` for x_of
        let at = |time: &str, tag: &str| TagCount { time: time.into(), ..row(tag, "2026-12-08", 10, 5) };
        let rows = [at("2026-12-08T20:00:00+01:00", "v1.0.0"), at("2026-12-08T21:00:00+01:00", "v1.0.1"), at("2026-12-09T06:00:00+01:00", "v1.0.2")];
        let x = attr_values(&svg(&rows), "class=\"guide\"", "x1");
        assert_eq!((x[0], x[2]), (80.0, 920.0));
        assert!(((x[2] - x[1]) - 9.0 * (x[1] - x[0])).abs() < 1.0, "{x:?}");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_a_tags_own_time_places_it_not_the_time_of_its_commit() {
        // the break: take `%(committerdate:iso-strict)%(*committerdate:iso-strict)` for `%(creatordate:iso-strict)` in list_tags
        let repo = tagged_repo();
        let d = &repo.0;
        // an annotated tag made before the commit it names, between v0.1.0-rc.1 and v0.1.0
        git_at(d, "2026-01-20T08:00:00+02:00", &["tag", "-a", "-m", "early", "v0.1.1", "v0.2.0-rc.1"]);
        let h = collect_history(d, &[], &[]).unwrap();
        assert_eq!(h.rows.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(), ["v0.1.0-rc.1", "v0.1.1", "v0.1.0", "v0.2.0-rc.1"]);
        assert_eq!(h.rows[1].time, "2026-01-20T08:00:00+02:00");
        let guides = attr_values(&svg(&h.rows), "class=\"guide\"", "x1");
        assert!(guides.windows(2).all(|w| w[0] <= w[1]), "never backwards: {guides:?}");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_an_old_counts_file_without_times_is_read_and_nothing_is_counted_again() {
        // the break: return None for TSV_HEAD_UNTIMED in parse_tsv
        let old = "# loc-history rules=2\ntag\tdate\tcode\ttest\tcrates_code\tcrates_test\nv0.1.0\t2026-02-01\t999\t888\t0\t0\n111111111\t2026-01-20\t7\t8\t0\t0\n";
        let cache = parse_tsv(old).unwrap();
        assert!(cache.iter().all(|r| r.time.is_empty()));
        let repo = tagged_repo();
        let points = [PointDef { date: "2026-01-20".into(), id: "1".repeat(40) }];
        let h = collect_history(&repo.0, &cache, &points).unwrap();
        assert_eq!(h.rows.iter().find(|r| r.tag == "v0.1.0").unwrap(), &timed("v0.1.0", "2026-02-01", 999, 888), "the count is kept, the time is filled in");
        assert_eq!(h.rows.iter().find(|r| r.tag == "111111111").unwrap(), &row("111111111", "2026-01-20", 7, 8), "not in git: no time");
        // a kept time of a commit that is gone stays
        let mut kept = cache.clone();
        kept[1].time = "2026-01-20T23:00:00+01:00".into();
        let h = collect_history(&repo.0, &parse_tsv(&tsv_text(&kept)).unwrap(), &points).unwrap();
        assert_eq!(h.rows.iter().find(|r| r.tag == "111111111").unwrap().time, "2026-01-20T23:00:00+01:00");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_one_row_and_rows_of_one_moment_or_minute_stay_inside_the_picture() {
        // the break: leave out the `t1 <= t0` branch of x_of
        let at = |time: &str, tag: &str| TagCount { time: time.into(), ..row(tag, "2026-01-01", 10, 5) };
        let one = vec![at("2026-01-01T10:00:00Z", "v1.0.0")];
        let same = vec![at("2026-01-01T10:00:00Z", "v1.0.0"), at("2026-01-01T10:00:00Z", "v1.0.1")];
        let minute = vec![at("2026-01-01T10:00:00Z", "v1.0.0"), at("2026-01-01T10:00:30Z", "v1.0.1")];
        for rows in [one, same, minute] {
            let s = svg(&rows);
            assert!(!s.contains("NaN") && !s.contains("inf"), "{s}");
            for (class, attr) in [("class=\"guide\"", "x1"), ("class=\"hit\"", "x"), ("class=\"date\"", "x"), ("class=\"tipbg\"", "x")] {
                assert!(attr_values(&s, class, attr).iter().all(|x| (0.0..=960.0).contains(x)), "{class}: {s}");
            }
        }
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_program_writes_the_chart_and_the_counts_next_to_the_report_and_reuses_them() {
        let repo = tagged_repo();
        fs::create_dir_all(repo.0.join("tools/loc-report")).unwrap();
        fs::write(repo.0.join("tools/loc-report/featuresets.toml"), "[[set]]\nname = \"All\"\nfeatures = [\"a\", \"main\"]\n").unwrap();
        let out = repo.0.join("docs/loc-report.md");
        fs::create_dir_all(repo.0.join("docs")).unwrap();
        let run = |extra: &[&str]| {
            let mut args: Vec<String> = ["--root", repo.0.to_str().unwrap(), "--out", out.to_str().unwrap()].map(String::from).to_vec();
            args.extend(extra.iter().map(|s| s.to_string()));
            execute(&args, Path::new("/unused"))
        };
        run(&[]).unwrap();
        let tsv_path = repo.0.join("docs/loc-history.tsv");
        let tsv = fs::read_to_string(&tsv_path).unwrap();
        assert!(tsv.contains("\nv0.1.0\t2026-02-01\t2026-02-01T12:00:00Z\t3\t7\t0\t0\n") && !tsv.contains("v0.0.1"), "{tsv}");
        let svg_text = fs::read_to_string(repo.0.join("docs/loc-history.svg")).unwrap();
        assert!(svg_text.starts_with("<svg") && svg_text.contains("v0.1.0"));
        let report = fs::read_to_string(&out).unwrap();
        assert!(report.contains("[![Code and test code per tag](loc-history.svg)](loc-history.svg)") && report.contains("- `v0.0.1`: it has no src/ folder"), "{report}");

        // a deliberately wrong number is kept: the tag is not counted again, and the file is not rewritten
        fs::write(&tsv_path, tsv.replace("Z\t3\t7\t", "Z\t30\t70\t")).unwrap();
        let before = fs::metadata(&tsv_path).unwrap().modified().unwrap();
        run(&[]).unwrap();
        assert!(fs::read_to_string(&out).unwrap().contains("| v0.1.0 | 2026-02-01 | 30 | 70 |  |"));
        assert_eq!(fs::metadata(&tsv_path).unwrap().modified().unwrap(), before);

        // other rules: everything is counted again
        fs::write(&tsv_path, fs::read_to_string(&tsv_path).unwrap().replace("rules=2", "rules=1")).unwrap();
        run(&[]).unwrap();
        assert!(fs::read_to_string(&out).unwrap().contains("| v0.1.0 | 2026-02-01 | 3 | 7 |  |"));
        assert!(fs::read_to_string(&tsv_path).unwrap().starts_with("# loc-history rules=2\n"));

        // --no-history: no section, no files
        fs::remove_file(&tsv_path).unwrap();
        fs::remove_file(repo.0.join("docs/loc-history.svg")).unwrap();
        run(&["--no-history"]).unwrap();
        assert!(!fs::read_to_string(&out).unwrap().contains("Lines of code per tag") && !tsv_path.exists() && !repo.0.join("docs/loc-history.svg").exists());

        // stdout: the section and the table, the cache is read from docs/ and nothing is written
        let args = parse_args(&["--root".to_string(), repo.0.to_str().unwrap().to_string()], Path::new("/unused")).unwrap();
        let generated = generate(&args).unwrap();
        assert!(generated.files.is_empty());
        assert!(generated.report.contains("are written only with `--out`") && generated.report.contains("| v0.2.0-rc.1 | 2026-03-01 | 4 | 7 |  |") && !generated.report.contains("](loc-history.svg)"), "{}", generated.report);
    }

    // spec: DEV-046
    #[test]
    fn dev_046_a_folder_without_git_says_so_and_is_no_error() {
        let tmp = Tmp::new(&[("src/main.rs", "fn main() {}\n"), ("cfg.toml", "[[set]]\nname = \"All\"\nfeatures = [\"main\"]\n")]);
        let out = tmp.0.join("out.md");
        let args: Vec<String> = ["--root", tmp.0.to_str().unwrap(), "--config", tmp.0.join("cfg.toml").to_str().unwrap(), "--out", out.to_str().unwrap()].map(String::from).to_vec();
        execute(&args, Path::new("/unused")).unwrap();
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.contains("## Lines of code per tag\n\nThe history per tag needs git") && !tmp.0.join("loc-history.svg").exists() && !tmp.0.join("loc-history.tsv").exists(), "{text}");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_axis_has_round_ticks_and_counts_are_written_with_thousands_spaces() {
        assert_eq!(nice_scale(98_754), (20_000, 100_000));
        assert_eq!(nice_scale(101_000), (50_000, 150_000));
        assert_eq!(nice_scale(50_000), (10_000, 50_000));
        assert_eq!(nice_scale(1_200), (500, 1_500));
        assert_eq!(nice_scale(7), (2, 8));
        assert_eq!(nice_scale(0), (1, 1));
        assert_eq!([0, 7, 700, 1_500, 20_000, 1_250].map(tick_label), ["0", "7", "700", "1.5k", "20k", "1250"]);
        assert_eq!([0, 999, 1_000, 98_754, 1_234_567].map(spaced), ["0", "999", "1 000", "98 754", "1 234 567"]);
    }

    fn attr_values(svg: &str, marker: &str, attr: &str) -> Vec<f64> {
        svg.split(marker).skip(1).map(|rest| rest.split(&format!("{attr}=\"")).nth(1).unwrap().split('"').next().unwrap().parse().unwrap()).collect()
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_svg_has_two_lines_a_column_with_a_popup_per_tag_and_labels_for_releases_only() {
        let rows = [row("v0.1.0-rc.1", "2026-01-01", 1_000, 200), row("v0.1.0", "2026-02-01", 98_754, 96_288), row("v0.2.0-rc.1", "2026-03-01", 99_000, 97_000), row("v0.2.0", "2026-03-02", 100_000, 98_000)];
        let s = svg(&rows);
        assert!(s.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\"") && s.trim_end().ends_with("</svg>"));
        assert!(!s.contains("<script") && !s.contains("href") && !s.contains("http://www.w3.org/1999/xlink") && s.contains("<rect width=\"960\" height=\"440\" fill=\"#ffffff\"/>"), "self-contained, white");
        assert!(s.contains(".tip,.guide{visibility:hidden}") && s.contains(".col:hover .tip,.col:hover .guide{visibility:visible}"));
        let lines: Vec<&str> = s.lines().filter(|l| l.starts_with("<polyline")).collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| l.split("points=\"").nth(1).unwrap().split(' ').count() == 4));
        assert!(lines[0].contains("#2563eb") && lines[1].contains("#ea580c") && lines[1].contains("stroke-dasharray"));
        assert_eq!(s.matches("<g class=\"col\">").count(), 4);
        assert_eq!(s.matches("<g class=\"tip\">").count(), 4);
        assert_eq!(s.matches("class=\"lbl\"").count(), 2, "only the releases are labelled");
        assert!(s.contains(">v0.1.0</text>") && s.contains(">v0.2.0</text>") && !s.contains("rotate(-45)\" text-anchor=\"end\">v0.1.0-rc"));
        assert_eq!(s.matches("r=\"3.5\"").count(), 4, "two releases, two lines");
        assert_eq!(s.matches("r=\"2\"").count(), 4);
        assert!(s.contains(">v0.1.0 · 2026-02-01</text>") && s.contains(">Code: 98 754</text>") && s.contains(">Test code: 96 288</text>"));
        assert!(s.contains("<title>v0.1.0 · 2026-02-01\nCode: 98 754\nTest code: 96 288</title>"), "the fallback");
        assert!(s.contains(">100k</text>") && s.contains(">0</text>") && s.contains(">20k</text>"));
        // the popup is right of the guide in the left half and left of it in the right half, inside the canvas
        let guides = attr_values(&s, "class=\"guide\"", "x1");
        let tips = attr_values(&s, "class=\"tipbg\"", "x");
        assert_eq!(guides.len(), 4);
        assert!(tips[0] > guides[0] && tips[3] + TIP_W < guides[3]);
        assert!(tips.iter().all(|&x| x >= 0.0 && x + TIP_W <= 960.0));
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_svg_escapes_text_and_survives_zero_and_one_tag() {
        let s = svg(&[row("v1.0.0<&\">", "2026-01-01", 5, 3)]);
        assert!(s.contains("v1.0.0&lt;&amp;&quot;&gt;") && !s.contains("<&\">"), "{s}");
        assert!(!s.contains("NaN") && !s.contains("inf"), "{s}");
        assert_eq!(s.matches("<g class=\"col\">").count(), 1);
        assert!(s.contains("points=\"500.0,"), "one tag is in the middle");
        let none = svg(&[]);
        assert!(!none.contains("NaN") && none.contains("</svg>"));
        assert_eq!(xml_escape("a&b<c>\"d'"), "a&amp;b&lt;c&gt;&quot;d&apos;");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_section_links_the_chart_and_lists_the_tags_newest_first() {
        let h = History { rows: vec![row("v0.1.0", "2026-02-01", 3, 7), row("v0.2.0-rc.1", "2026-03-01", 4, 7)], skipped: vec![("v0.0.1".into(), "it has no src/ folder".into())] };
        let text = history_section(&h, true);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "## Lines of code per tag");
        assert_eq!(lines[2], "[![Code and test code per tag](loc-history.svg)](loc-history.svg)");
        assert!(lines[4].contains("hovering a tag shows its counts"));
        let at = |l: &str| lines.iter().position(|x| *x == l).unwrap_or_else(|| panic!("{l:?} in\n{text}"));
        assert!(at("<details>") < at("| Tag | Date | Code | Test code | Added |") && at("| v0.2.0-rc.1 | 2026-03-01 | 4 | 7 |  |") < at("| v0.1.0 | 2026-02-01 | 3 | 7 |  |") && at("| v0.1.0 | 2026-02-01 | 3 | 7 |  |") < at("</details>"));
        assert_eq!(lines[at("<summary>Numbers per tag</summary>") + 1], "", "a blank line, so the table renders inside the details");
        assert_eq!(lines[at("</details>") - 1], "");
        assert!(at("</details>") < at("- `v0.0.1`: it has no src/ folder"));
        let none = history_section(&History::default(), true);
        assert!(none.contains("There are no tags yet") && !none.contains("loc-history.svg") && !none.contains("<details>"), "{none}");
        // in the report it comes after the note and before the summary
        let mut r = fixed();
        r.history = Some(text);
        let report = render(&r);
        let (note, section, summary) = (report.find("The test share is").unwrap(), report.find("## Lines of code per tag").unwrap(), report.find("## Summary").unwrap());
        assert!(note < section && section < summary);
        assert!(report[section..summary].ends_with("\n\n"));
    }
    // ---- DEV-129: the big features that came with a tag ----

    fn marked(tag: &str, date: &str, code: usize, added: &[&str]) -> TagCount {
        TagCount { added: added.iter().map(|a| a.to_string()).collect(), ..row(tag, date, code, code / 2) }
    }

    fn milestone_rows() -> Vec<TagCount> {
        vec![
            marked("v0.1.0-rc.1", "2026-01-01", 1_000, &[]),
            marked("v0.1.0", "2026-02-01", 98_754, &["Mail", "Calendar (CalDAV)"]),
            marked("v0.2.0-rc.1", "2026-03-01", 99_000, &["Matrix chat"]),
            marked("v0.2.0", "2026-03-02", 100_000, &[]),
        ]
    }

    /// The first `cx`/`cy` of every marker group of the chart.
    fn marker_discs(svg: &str) -> Vec<(f64, f64)> {
        svg.split("<g class=\"marker\">")
            .skip(1)
            .map(|piece| {
                let piece = piece.split("</g>").next().unwrap();
                (attr_values(piece, "class=\"mkbg\"", "cx")[0], attr_values(piece, "class=\"mkbg\"", "cy")[0])
            })
            .collect()
    }

    // spec: DEV-129
    #[test]
    fn dev_129_the_milestones_are_read_and_a_wrong_file_is_an_error() {
        let defs = parse_milestones("[[tag]]\nname = \"v0.1.0\"\nadded = [\"Mail\", \"Calendar\"]\n\n[[tag]]\nname = \"v0.2.0-rc.1\"\nadded = [\"Typst export\"]\n").unwrap();
        assert_eq!(defs, [MilestoneDef { name: "v0.1.0".into(), added: vec!["Mail".into(), "Calendar".into()] }, MilestoneDef { name: "v0.2.0-rc.1".into(), added: vec!["Typst export".into()] }]);
        assert!(parse_milestones("").unwrap().is_empty(), "a file without entries is no error");
        for (text, fragment) in [
            ("[[tag]]\nname = \"v1.0.0\"\n", "missing field"),
            ("[[tag]]\nname = \"v1.0.0\"\nadded = []\n", "one to three names"),
            ("[[tag]]\nname = \"v1.0.0\"\nadded = [\"a\", \"b\", \"c\", \"d\"]\n", "one to three names"),
            ("[[tag]]\nname = \"v1.0.0\"\nadded = [\"a\", \"  \"]\n", "none of them empty"),
            ("[[tag]]\nname = \"v1.0.0\"\nadded = [\"a\"]\n[[tag]]\nname = \"v1.0.0\"\nadded = [\"b\"]\n", "twice"),
            ("[[tag]]\nname = \"v1.0.0\"\nadded = [\"a\"]\nnote = 1\n", "unknown field"),
            ("[[tag\n", "is wrong"),
        ] {
            let err = parse_milestones(text).unwrap_err();
            assert!(err.contains(MILESTONES_REL) && err.contains(fragment), "{text:?}: {err}");
        }
        assert_eq!(version_key("v0.9.0"), Some((0, 9, 0, u64::MAX)));
        assert!(version_key("v0.9.0-rc.2") < version_key("v0.9.0") && version_key("v0.9.0") < version_key("v0.10.0-rc.1"));
        assert_eq!([version_key("nightly"), version_key("v1.2"), version_key("v1.2.3.4"), version_key("v1.2.x"), version_key("v1.2.3-beta")], [None; 5]);
    }

    // spec: DEV-129
    #[test]
    fn dev_129_an_unknown_tag_is_an_error_but_a_future_tag_and_a_missing_file_are_not() {
        let fresh = || History { rows: vec![row("v0.1.0-rc.1", "2026-01-01", 1, 1), row("v0.1.0", "2026-02-01", 2, 1), row("v0.2.0-rc.1", "2026-03-01", 3, 1)], skipped: vec![("v0.0.1".into(), "it has no src/ folder".into())] };
        let def = |name: &str, added: &[&str]| MilestoneDef { name: name.into(), added: added.iter().map(|a| a.to_string()).collect() };

        let mut h = fresh();
        apply_milestones(&mut h, vec![def("v0.1.0", &[" Mail ", "Calendar"]), def("v0.0.1", &["First"]), def("v0.2.0", &["Typst export"]), def("v0.3.0-rc.1", &["Chat"])]).unwrap();
        assert_eq!(h.rows[1].added, ["Mail", "Calendar"], "the names are trimmed");
        assert!(h.rows[0].added.is_empty() && h.rows[2].added.is_empty());
        assert_eq!((h.rows.len(), h.skipped.len()), (3, 1), "an uncounted tag, the release about to be made and a later version change nothing");

        for unknown in ["v0.1.5", "v0.1.0-rc.2", "nightly", "v0.0.0", "0.1.0"] {
            let err = apply_milestones(&mut fresh(), vec![def(unknown, &["x"])]).unwrap_err();
            assert!(err.contains(&format!("`{unknown}`")) && err.contains("does not exist") && err.contains(MILESTONES_REL), "{err}");
        }
        let mut none = History::default();
        apply_milestones(&mut none, vec![def("v0.1.0", &["x"])]).unwrap();
        assert!(none.rows.is_empty(), "a repository without tags: every entry waits for its tag");

        let tmp = Tmp::new(&[]);
        assert!(load_milestones(&tmp.0).unwrap().is_empty(), "a missing file means no milestones");
        let tmp = Tmp::new(&[("tools/loc-report/milestones.toml", "[[tag]]\nname = \"v0.1.0\"\nadded = [\"Mail\"]\n")]);
        assert_eq!(load_milestones(&tmp.0).unwrap(), [def("v0.1.0", &["Mail"])]);
        let tmp = Tmp::new(&[("tools/loc-report/milestones.toml", "[[tag]]\nname = \"v0.1.0\"\n")]);
        assert!(load_milestones(&tmp.0).is_err());
    }

    // spec: DEV-129
    #[test]
    fn dev_129_the_chart_has_numbered_markers_and_a_legend_below_the_plot() {
        let s = svg(&milestone_rows());
        // two tags are marked; the image is as tall as the legend needs: two columns of one entry, the taller has a line for the tag and two names
        let expected_h = 440 + 30 + 14 * 3 + 8;
        assert!(s.contains(&format!("viewBox=\"0 0 960 {expected_h}\" width=\"960\" height=\"{expected_h}\"")) && s.contains(&format!("<rect width=\"960\" height=\"{expected_h}\" fill=\"#ffffff\"/>")), "{s}");
        assert!(!s.contains("<script") && !s.contains("href"));
        assert_eq!(s.matches("<g class=\"marker\">").count(), 2);
        let numbers: Vec<&str> = s.lines().filter(|l| l.starts_with("<text class=\"mk\"")).map(|l| l.split('>').nth(1).unwrap().trim_end_matches("</text")).collect();
        assert_eq!(numbers, ["1", "2", "1", "2"], "a number in the chart and in the legend each");
        // the legend is plain text of the picture (no popup, no hover): the tag and one line per name, below the plot, inside the image
        for (class, text) in [("tiphead", "v0.1.0"), ("lbl", "Mail"), ("lbl", "Calendar (CalDAV)"), ("tiphead", "v0.2.0-rc.1"), ("lbl", "Matrix chat")] {
            let line = s.lines().find(|l| l.starts_with(&format!("<text class=\"{class}\" x=")) && l.ends_with(&format!(">{text}</text>"))).unwrap_or_else(|| panic!("{text} in the legend of\n{s}"));
            let y = attr_values(line, "<text", "y")[0];
            assert!(y > 440.0 && y < expected_h as f64, "{text}: y {y}");
        }
        assert!(s.contains("Added with a tag"));
        // the legend columns: the second entry is right of the first, both in the picture
        let tags_x: Vec<f64> = s.lines().filter(|l| l.starts_with("<text class=\"tiphead\"") && attr_values(l, "<text", "y")[0] > 440.0 && l.contains(">v0.")).map(|l| attr_values(l, "<text", "x")[0]).collect();
        assert_eq!(tags_x.len(), 2);
        assert!(tags_x[0] < tags_x[1] && tags_x[1] < 960.0);
        // a marker is above (or below) the point of its tag and joined to it by a line; the rest of DEV-046 stays
        assert_eq!(s.matches("<g class=\"col\">").count(), 4);
        assert_eq!(s.matches("class=\"mkline\"").count(), 2);
        assert!(s.contains(".mk{font-size:10px"));
        for (cx, cy) in marker_discs(&s) {
            assert!((0.0..=960.0).contains(&cx) && (34.0..=PLOT_BOTTOM).contains(&cy), "{cx} {cy}");
        }
    }

    // spec: DEV-129
    #[test]
    fn dev_129_markers_never_cover_each_other() {
        // a tag after the other, all marked and all at one moment, as dense as it gets
        let rows: Vec<TagCount> = (0..47).map(|i| marked(&format!("v0.{i}.0"), "2026-01-01", 1_000 + 100 * i, &["A feature"])).collect();
        let s = svg(&rows);
        let discs = marker_discs(&s);
        assert_eq!(discs.len(), 47);
        for (i, a) in discs.iter().enumerate() {
            for b in &discs[i + 1..] {
                assert!(((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() >= 2.0 * MARK_R, "{a:?} and {b:?} touch");
            }
        }
        assert!(!s.contains("NaN") && !s.contains("inf"));
        // 47 entries in three columns of 16: the picture is as tall as the legend (16 entries of 2 lines)
        assert!(s.contains(&format!("height=\"{}\"", 440 + 30 + 16 * (14 * 2 + 8))), "{}", s.lines().next().unwrap());
    }

    // spec: DEV-129
    #[test]
    fn dev_129_the_popup_lists_the_names_and_everything_is_escaped() {
        let s = svg(&[marked("v0.9.0", "2026-01-01", 10, &[]), marked("v1.0.0<&>", "2026-02-01", 20, &["A<b> & \"C\"", "x'y"])]);
        assert_eq!(attr_values(&s, "class=\"tipbg\"", "height"), [62.0, 94.0], "as tall as its text: 3 lines, and 3 + 2 names");
        assert!(s.contains(">+ A&lt;b&gt; &amp; &quot;C&quot;</text>") && s.contains(">+ x&apos;y</text>"));
        assert!(s.contains("<title>v1.0.0&lt;&amp;&gt; · 2026-02-01\nCode: 20\nTest code: 10\n+ A&lt;b&gt; &amp; &quot;C&quot;\n+ x&apos;y</title>"), "the fallback");
        // the legend and the marker's own title: escaped as well
        assert!(s.contains(">A&lt;b&gt; &amp; &quot;C&quot;</text>") && s.contains(">v1.0.0&lt;&amp;&gt;</text>") && s.contains("<title>1: v1.0.0&lt;&amp;&gt; · A&lt;b&gt; &amp; &quot;C&quot;, x&apos;y</title>"));
        assert!(!s.contains("A<b>") && !s.contains("v1.0.0<") && !s.contains("x'y"), "{s}");
        // the popup stays inside the picture
        assert!(attr_values(&s, "class=\"tipbg\"", "y").iter().zip([62.0, 94.0]).all(|(y, h)| y + h <= PLOT_BOTTOM));
    }

    // spec: DEV-129
    #[test]
    fn dev_129_without_milestones_the_chart_is_the_one_of_dev_046() {
        let rows = [row("v0.1.0-rc.1", "2026-01-01", 1_000, 200), row("v0.1.0", "2026-02-01", 98_754, 96_288)];
        let s = svg(&rows);
        assert!(s.contains("viewBox=\"0 0 960 440\" width=\"960\" height=\"440\"") && s.contains("<rect width=\"960\" height=\"440\" fill=\"#ffffff\"/>"));
        assert!(!s.contains("marker") && !s.contains("mkbg") && !s.contains("class=\"mk\"") && !s.contains("Added with a tag"));
        assert_eq!(s.matches("<style>").count(), 1);
        assert_eq!(attr_values(&s, "class=\"tipbg\"", "height"), [62.0, 62.0]);
        // and the text of the report does not mention markers
        let text = history_section(&History { rows: rows.to_vec(), skipped: Vec::new() }, true);
        assert!(!text.contains("numbered markers"), "{text}");
    }

    // spec: DEV-129
    #[test]
    fn dev_129_the_table_has_an_added_column() {
        let h = History { rows: vec![marked("v0.1.0", "2026-02-01", 3, &["Mail", "Calendar | CalDAV"]), marked("v0.2.0-rc.1", "2026-03-01", 4, &[]), marked("v0.2.0", "2026-03-02", 5, &["Typst export"])], skipped: Vec::new() };
        let text = history_section(&h, true);
        assert!(text.contains("| Tag | Date | Code | Test code | Added |\n|---|---|---:|---:|---|\n"), "{text}");
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"| v0.2.0 | 2026-03-02 | 5 | 2 | Typst export |"));
        assert!(lines.contains(&"| v0.1.0 | 2026-02-01 | 3 | 1 | Mail, Calendar \\| CalDAV |"), "a bar in a name does not break the table");
        assert!(lines.contains(&"| v0.2.0-rc.1 | 2026-03-01 | 4 | 2 |  |"), "a tag without names has an empty cell");
        assert!(text.contains("The numbered markers on the code line, listed below the chart,"));
    }

    // spec: DEV-129
    #[test]
    fn dev_129_a_release_that_grew_without_an_entry_is_named_in_a_note() {
        let rows = |added_at: Option<usize>| -> Vec<TagCount> {
            let mut rows = vec![marked("v0.1.0", "2026-01-01", 1_000, &[]), marked("v0.2.0-rc.1", "2026-02-01", 1_040, &[]), marked("v0.2.0", "2026-02-02", 1_060, &[])];
            if let Some(i) = added_at {
                rows[i].added = vec!["A feature".into()];
            }
            rows
        };
        assert_eq!(releases_without_milestones(&rows(None)), [("v0.2.0".to_string(), 6)]);
        assert!(releases_without_milestones(&rows(Some(1))).is_empty(), "an entry at a tag in between");
        assert!(releases_without_milestones(&rows(Some(2))).is_empty(), "an entry at the release");
        assert_eq!(releases_without_milestones(&rows(Some(0))), [("v0.2.0".to_string(), 6)], "the entry of the previous release does not count");
        let mut small = rows(None);
        small[2].code = 1_049;
        assert!(releases_without_milestones(&small).is_empty(), "4.9 % is less than 5 %");
        small[2].code = 1_050;
        assert_eq!(releases_without_milestones(&small), [("v0.2.0".to_string(), 5)], "5 % is enough");
        let mut rc_only = rows(None);
        rc_only[1].code = 2_000;
        rc_only[2].code = 1_010;
        assert!(releases_without_milestones(&rc_only).is_empty(), "only releases are compared, and an rc is never named");
        assert!(releases_without_milestones(&rows(None)[..1]).is_empty(), "the first release has no previous one");
        assert!(releases_without_milestones(&[]).is_empty());
        // two releases without an entry in a row: both are named, each against its own predecessor
        let mut twice = rows(None);
        twice.push(marked("v0.3.0", "2026-03-01", 1_200, &[]));
        assert_eq!(releases_without_milestones(&twice), [("v0.2.0".to_string(), 6), ("v0.3.0".to_string(), 13)]);

        let text = history_section(&History { rows: rows(None), skipped: Vec::new() }, true);
        assert!(text.contains("Note: the production code of `v0.2.0` (+6 %) grew by 5 % or more since the previous release") && text.contains("Add them to `tools/loc-report/milestones.toml`."), "{text}");
        assert!(text.find("Note: ").unwrap() < text.find("<details>").unwrap());
        let none = history_section(&History { rows: rows(Some(2)), skipped: Vec::new() }, true);
        assert!(!none.contains("Note:"), "{none}");
    }

    // spec: DEV-129
    #[test]
    fn dev_129_the_program_reads_the_milestones_below_the_root() {
        let repo = tagged_repo();
        fs::create_dir_all(repo.0.join("tools/loc-report")).unwrap();
        fs::write(repo.0.join("tools/loc-report/featuresets.toml"), "[[set]]\nname = \"All\"\nfeatures = [\"a\", \"main\"]\n").unwrap();
        let milestones = repo.0.join("tools/loc-report/milestones.toml");
        let out = repo.0.join("docs/loc-report.md");
        fs::create_dir_all(repo.0.join("docs")).unwrap();
        let run = || {
            let args: Vec<String> = ["--root", repo.0.to_str().unwrap(), "--out", out.to_str().unwrap()].map(String::from).to_vec();
            execute(&args, Path::new("/unused"))
        };
        // the tag that was not counted (v0.0.1) and the one that is about to be made (v0.3.0) are fine
        fs::write(&milestones, "[[tag]]\nname = \"v0.0.1\"\nadded = [\"Nothing\"]\n[[tag]]\nname = \"v0.1.0\"\nadded = [\"Mail\", \"Typst export\"]\n[[tag]]\nname = \"v0.3.0\"\nadded = [\"Later\"]\n").unwrap();
        run().unwrap();
        let report = fs::read_to_string(&out).unwrap();
        assert!(report.contains("| v0.1.0 | 2026-02-01 | 3 | 7 | Mail, Typst export |") && !report.contains("Later") && !report.contains("Nothing"), "{report}");
        let svg_text = fs::read_to_string(repo.0.join("docs/loc-history.svg")).unwrap();
        assert!(svg_text.contains(">Typst export</text>") && svg_text.contains(">1</text>") && !svg_text.contains("Later"), "{svg_text}");
        assert!(!fs::read_to_string(repo.0.join("docs/loc-history.tsv")).unwrap().contains("Mail"), "the counts file holds no names");

        // a tag that does not exist stops the report, and names the file
        fs::write(&milestones, "[[tag]]\nname = \"v0.1.5\"\nadded = [\"Typo\"]\n").unwrap();
        let err = run().unwrap_err();
        assert!(err.contains("v0.1.5") && err.contains("milestones.toml"), "{err}");

        // no file: the chart of DEV-046
        fs::remove_file(&milestones).unwrap();
        run().unwrap();
        let plain = fs::read_to_string(repo.0.join("docs/loc-history.svg")).unwrap();
        assert!(!plain.contains("marker") && plain.contains("height=\"440\""), "{plain}");
    }

    /// Validate against the tags available in this checkout, using the report's rules for the
    /// part of the history covered by a checkout with check tags.
    fn validate_repository_milestone_tags(tags: Vec<(String, String)>, mut defs: Vec<MilestoneDef>) -> Result<(), String> {
        if tags.iter().any(|(tag, _)| tag.contains("-rc.") && version_key(tag).is_some()) {
            let oldest = tags.iter().filter_map(|(tag, _)| version_key(tag)).min().unwrap();
            defs.retain(|def| version_key(&def.name).is_none_or(|key| key >= oldest));
        } else {
            // The GitHub mirror has a subset of the release tags and no check tags.
            defs.retain(|def| tags.iter().any(|(tag, _)| *tag == def.name));
        }
        let rows = tags.into_iter().map(|(tag, date)| row(&tag, &date, 0, 0)).collect();
        apply_milestones(&mut History { rows, skipped: Vec::new() }, defs)
    }

    // spec: DEV-129
    #[test]
    fn dev_129_repository_milestones_accept_sparse_release_tags() {
        let tags = ["v0.2.0", "v0.8.2"].map(|tag| (tag.into(), String::new())).to_vec();
        let defs = ["v0.2.0", "v0.4.0-rc.1", "v0.6.3", "v0.7.1", "v0.8.1", "v0.9.0"].map(|name| MilestoneDef { name: name.into(), added: vec!["Milestone".into()] }).into();
        validate_repository_milestone_tags(tags, defs).unwrap();
    }

    // spec: DEV-129
    #[test]
    fn dev_129_repository_milestones_require_past_tags_when_check_tags_exist() {
        let tags = ["v0.4.0-rc.1", "v0.8.2"].map(|tag| (tag.into(), String::new())).to_vec();
        let def = |name: &str| MilestoneDef { name: name.into(), added: vec!["Milestone".into()] };
        validate_repository_milestone_tags(tags.clone(), vec![def("v0.2.0"), def("v0.4.0-rc.1"), def("v0.8.2"), def("v0.9.0-rc.1")]).unwrap();
        for missing in ["v0.6.3", "v0.7.0-rc.1"] {
            let err = validate_repository_milestone_tags(tags.clone(), vec![def("v0.2.0"), def("v0.4.0-rc.1"), def(missing)]).unwrap_err();
            assert!(err.contains(&format!("`{missing}`")), "{err}");
        }
    }

    // spec: DEV-129
    #[test]
    fn dev_129_the_milestones_of_this_repository_are_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let defs = load_milestones(root).unwrap();
        assert!(defs.len() > 5, "the file is there and has entries");
        for def in &defs {
            assert!(version_key(&def.name).is_some(), "{} is no tag name", def.name);
            for name in &def.added {
                assert!(name.chars().count() <= 24, "{name:?} of {} is longer than 24 characters", def.name);
            }
        }
        let keys: Vec<_> = defs.iter().map(|d| version_key(&d.name)).collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]), "the entries are in the order of the tags");
        if is_git_root(root) {
            validate_repository_milestone_tags(list_tags(root).unwrap().into_iter().map(|(tag, date, _)| (tag, date)).collect(), defs).unwrap();
        }
    }
}
