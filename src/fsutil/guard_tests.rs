//! The guard of DATA-010 and DATA-004 (#1366): no source file outside the file module calls a file
//! function that can lose or tear user data. Plain `std` only, so the scanner stands on its own.
//!
//! The scanner reads the text of a file the way the compiler does at the places that matter: it
//! blanks comments and the insides of string, raw string and char literals ([`mask`]), so a
//! `fs::write(` in a doc comment or a message is no call and braces in a string do not count. It
//! then blanks every item that a `#[cfg(test)]` (or `#[cfg(all(test, ...))]`) attribute belongs to
//! ([`live_code`]): a test helper, a `mod tests { ... }`, a `mod x;` line, one statement, one field.
//! Everything else, **also the code after a test helper**, is real code and is looked at.

use std::fs;
use std::path::{Path, PathBuf};

/// The calls that only `fsutil` (and the crate under it) may make.
const BANNED: [&str; 8] = ["fs::write(", "File::create(", "File::open(", "OpenOptions", "fs::copy(", "fs::rename(", "fs::read(", "fs::read_to_string("];

/// One use of a banned call in real code.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Hit {
    /// 1-based line.
    pub line: usize,
    /// The line as written, trimmed.
    pub text: String,
    /// Position in the masked text (in characters).
    pub offset: usize,
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The end (exclusive) of a string literal whose opening quote is at `open`.
fn string_end(c: &[char], open: usize) -> usize {
    let mut k = open + 1;
    while k < c.len() {
        match c[k] {
            '\\' => k += 2,
            '"' => return k + 1,
            _ => k += 1,
        }
    }
    c.len()
}

/// If a raw string (`r"…"`, `r#"…"#`, `br##"…"##`) starts at `i`: where its inside starts and ends,
/// and where the literal ends.
fn raw_string(c: &[char], i: usize) -> Option<(usize, usize, usize)> {
    if c[i] != 'r' {
        return None;
    }
    // `r` must start a word (or follow the `b` of `br`, which starts one), not end `for` or `bar`
    let word_start = i == 0 || !is_ident(c[i - 1]) || (c[i - 1] == 'b' && (i < 2 || !is_ident(c[i - 2])));
    if !word_start {
        return None;
    }
    let mut k = i + 1;
    while c.get(k) == Some(&'#') {
        k += 1;
    }
    if c.get(k) != Some(&'"') {
        return None;
    }
    let hashes = k - (i + 1);
    let inner = k + 1;
    let mut j = inner;
    while j < c.len() {
        if c[j] == '"' && (1..=hashes).all(|h| c.get(j + h) == Some(&'#')) {
            return Some((inner, j, j + 1 + hashes));
        }
        j += 1;
    }
    Some((inner, c.len(), c.len()))
}

/// The text with comments and the insides of string and char literals replaced by spaces (new lines
/// stay), so every position and line number is the same as in the text.
pub(super) fn mask(text: &str) -> Vec<char> {
    let c: Vec<char> = text.chars().collect();
    let mut out = c.clone();
    let blank = |out: &mut Vec<char>, from: usize, to: usize| {
        for ch in out.iter_mut().take(to.min(c.len())).skip(from) {
            if *ch != '\n' && *ch != '\r' {
                *ch = ' ';
            }
        }
    };
    let mut i = 0;
    while i < c.len() {
        if c[i] == '/' && c.get(i + 1) == Some(&'/') {
            let end = (i..c.len()).find(|&k| c[k] == '\n').unwrap_or(c.len());
            blank(&mut out, i, end);
            i = end;
        } else if c[i] == '/' && c.get(i + 1) == Some(&'*') {
            // block comments nest in Rust
            let (mut depth, mut k) = (1, i + 2);
            while k < c.len() && depth > 0 {
                if c[k] == '/' && c.get(k + 1) == Some(&'*') {
                    depth += 1;
                    k += 2;
                } else if c[k] == '*' && c.get(k + 1) == Some(&'/') {
                    depth -= 1;
                    k += 2;
                } else {
                    k += 1;
                }
            }
            blank(&mut out, i, k);
            i = k;
        } else if let Some((from, to, end)) = raw_string(&c, i) {
            blank(&mut out, from, to);
            i = end;
        } else if c[i] == '"' {
            let end = string_end(&c, i);
            blank(&mut out, i + 1, end.saturating_sub(1));
            i = end;
        } else if c[i] == '\'' {
            if c.get(i + 1) == Some(&'\\') {
                // an escape: `'\n'`, `'\''`, `'\u{1F600}'`; the closing quote is the next one after the escaped character
                let mut k = i + 3;
                while k < c.len() && c[k] != '\'' && c[k] != '\n' {
                    k += 1;
                }
                blank(&mut out, i + 1, k);
                i = (k + 1).min(c.len());
            } else if c.get(i + 2) == Some(&'\'') && c.get(i + 1) != Some(&'\'') {
                blank(&mut out, i + 1, i + 2);
                i += 3;
            } else {
                // a lifetime or a label
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The end (exclusive) of the `[ ... ]` that opens at `open`, in masked text.
fn bracket_end(m: &[char], open: usize) -> usize {
    let mut depth = 0;
    for (k, &ch) in m.iter().enumerate().skip(open) {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    m.len()
}

/// Whether the attribute `#[…]` / `#![…]` whose brackets start at `open` is `cfg(test)` or
/// `cfg(all(test, …))`: what is compiled only for tests. `cfg(any(test, …))`, `cfg(not(test))` and
/// `cfg_attr` are not.
fn is_test_attr(m: &[char], open: usize) -> bool {
    let end = bracket_end(m, open);
    let inner: String = m[open + 1..end.saturating_sub(1).max(open + 1)].iter().filter(|c| !c.is_whitespace()).collect();
    inner == "cfg(test)" || inner.starts_with("cfg(all(test,") || inner == "cfg(all(test))"
}

/// The first word at `k` (after white space), and where it ends.
fn word_at(m: &[char], mut k: usize) -> (String, usize) {
    while k < m.len() && m[k].is_whitespace() {
        k += 1;
    }
    let s = k;
    while k < m.len() && is_ident(m[k]) {
        k += 1;
    }
    (m[s..k].iter().collect(), k)
}

/// If a macro call starts at `k` (`name!`, `a::b::name!`), its opening bracket: `{`, `(` or `[`.
fn macro_call_bracket(m: &[char], mut k: usize) -> Option<char> {
    loop {
        let (w, after) = word_at(m, k);
        if w.is_empty() {
            return None;
        }
        k = after;
        while k < m.len() && m[k].is_whitespace() {
            k += 1;
        }
        if m.get(k) == Some(&':') && m.get(k + 1) == Some(&':') {
            k += 2;
        } else if m.get(k) == Some(&'!') {
            k += 1;
            while k < m.len() && m[k].is_whitespace() {
                k += 1;
            }
            return m.get(k).copied().filter(|c| matches!(c, '{' | '(' | '['));
        } else {
            return None;
        }
    }
}

/// The end (exclusive) of the item, field, variant or statement that starts at `start` in masked
/// text: after the `;` that ends it, after the `}` that closes its block when it is a block item
/// (`fn`, `mod`, `impl`, `struct`, `enum`, `trait`, `union`, `macro_rules`, a bare block, `if`, `match`,
/// `for`, `while`, `loop`) or a macro call with braces (`thread_local! { … }`, also with a path), after the `;` of a
/// macro call with `(…)` or `[…]`, after a `,` that ends a field or a variant, or before the closing bracket of
/// what contains it (the last field). The ends lean towards **less** skipped: an `if … else`, which ends at
/// the first block, leaves its `else` in view.
pub(super) fn item_end(m: &[char], start: usize) -> usize {
    let mut k = start;
    let (mut block_item, mut plain_decl) = (false, false);
    loop {
        while k < m.len() && m[k].is_whitespace() {
            k += 1;
        }
        if k >= m.len() {
            break;
        }
        if m[k] == '{' {
            block_item = true;
            break;
        }
        if !is_ident(m[k]) {
            break;
        }
        let (w, after) = word_at(m, k);
        match w.as_str() {
            "pub" => {
                k = after;
                while k < m.len() && m[k].is_whitespace() {
                    k += 1;
                }
                // `pub(crate)`, `pub(in path)`
                if m.get(k) == Some(&'(') {
                    k = m[k..].iter().position(|&c| c == ')').map_or(m.len(), |p| k + p + 1);
                }
            }
            "unsafe" | "async" | "default" => k = after,
            "extern" => {
                k = after;
                while k < m.len() && m[k].is_whitespace() {
                    k += 1;
                }
                // the ABI string: `extern "C" fn`, `extern "C" { … }`
                if m.get(k) == Some(&'"') {
                    k = string_end(m, k);
                }
            }
            "const" => {
                let (next, _) = word_at(m, after);
                if matches!(next.as_str(), "fn" | "unsafe" | "async" | "extern") {
                    k = after;
                } else {
                    plain_decl = true;
                    break;
                }
            }
            "fn" | "mod" | "impl" | "trait" | "enum" | "struct" | "union" | "macro_rules" | "if" | "match" | "for" | "while" | "loop" => {
                block_item = true;
                break;
            }
            "let" | "static" | "type" | "use" | "return" | "break" | "continue" => {
                plain_decl = true;
                break;
            }
            _ => {
                // a macro call, also with a path (`std::thread_local! { … }`): braces end it at the closing brace,
                // `(…)` and `[…]` at the `;` after them (#1418)
                match macro_call_bracket(m, k) {
                    Some('{') => block_item = true,
                    Some(_) => plain_decl = true,
                    None => {}
                }
                break;
            }
        }
    }
    let mut depth = 0i32;
    for (j, &ch) in m.iter().enumerate().skip(start) {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return j;
                }
                if depth == 0 && ch == '}' && block_item {
                    return j + 1;
                }
            }
            ';' if depth == 0 => return j + 1,
            ',' if depth == 0 && !block_item && !plain_decl => return j + 1,
            _ => {}
        }
    }
    m.len()
}

/// The masked text with every item of a test-only attribute blanked, and the whole text when a
/// `#![cfg(test)]` stands among the inner attributes before any code.
pub(super) fn live_code(text: &str) -> Vec<char> {
    let mut m = mask(text);
    // inner attributes: white space and `#![…]` only, up to the first code
    let mut k = 0;
    loop {
        while k < m.len() && m[k].is_whitespace() {
            k += 1;
        }
        if m.get(k) == Some(&'#') && m.get(k + 1) == Some(&'!') && m.get(k + 2) == Some(&'[') {
            if is_test_attr(&m, k + 2) {
                return vec![' '; m.len()];
            }
            k = bracket_end(&m, k + 2);
        } else {
            break;
        }
    }
    let blank = |m: &mut Vec<char>, from: usize, to: usize| {
        for ch in m.iter_mut().take(to).skip(from) {
            if *ch != '\n' && *ch != '\r' {
                *ch = ' ';
            }
        }
    };
    let mut i = 0;
    while i < m.len() {
        if m[i] == '#' && m.get(i + 1) == Some(&'[') {
            let attr_end = bracket_end(&m, i + 1);
            if is_test_attr(&m, i + 1) {
                // the item starts after this attribute and any further ones
                let mut s = attr_end;
                loop {
                    while s < m.len() && m[s].is_whitespace() {
                        s += 1;
                    }
                    if m.get(s) == Some(&'#') && m.get(s + 1) == Some(&'[') {
                        s = bracket_end(&m, s + 1);
                    } else {
                        break;
                    }
                }
                let end = item_end(&m, s).max(attr_end);
                blank(&mut m, i, end);
                i = end;
            } else {
                i = attr_end;
            }
        } else {
            i += 1;
        }
    }
    m
}

/// The uses of a banned call in the real code of one source file (`name`: its file name). The files
/// `*_tests.rs` are test code and have none.
pub(super) fn hits(name: &str, text: &str) -> Vec<Hit> {
    if name.ends_with("_tests.rs") {
        return Vec::new();
    }
    let live = live_code(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut found: Vec<usize> = Vec::new();
    for b in BANNED {
        let pat: Vec<char> = b.chars().collect();
        let mut i = 0;
        while i + pat.len() <= live.len() {
            if live[i..i + pat.len()] == pat[..] {
                found.push(i);
                i += pat.len();
            } else {
                i += 1;
            }
        }
    }
    found.sort_unstable();
    let mut out: Vec<Hit> = Vec::new();
    for offset in found {
        let line = live[..offset].iter().filter(|&&c| c == '\n').count() + 1;
        if out.last().is_some_and(|h| h.line == line) {
            continue;
        }
        out.push(Hit { line, text: lines.get(line - 1).map_or(String::new(), |l| l.trim().to_string()), offset });
    }
    out
}

/// Where the functions called `name` are in the masked text: from the `fn` to the end of the body.
fn function_ranges(m: &[char], name: &str) -> Vec<(usize, usize)> {
    let pat: Vec<char> = format!("fn {name}").chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + pat.len() < m.len() {
        let starts_word = i == 0 || !is_ident(m[i - 1]);
        if starts_word && m[i..i + pat.len()] == pat[..] && !is_ident(m[i + pat.len()]) {
            out.push((i, item_end(m, i)));
        }
        i += 1;
    }
    out
}

/// A place where a banned call is on purpose: the file (from the root of the repository, with `/`),
/// the function, and why it is no user data or why `fsutil` cannot do it. The guard checks that each
/// entry is still needed (the file and the function exist and have a banned call), so the list only
/// shrinks.
struct Exception {
    file: &'static str,
    function: &'static str,
    reason: &'static str,
}

const EXCEPTIONS: &[Exception] = &[
    Exception {
        file: "build.rs",
        function: "main",
        reason: "the build script runs before the program and the crates it uses exist; it reads the repository's CHANGELOG.md and writes generated source into Cargo's own OUT_DIR of this build",
    },
    Exception { file: "src/console.rs", function: "attach_parent", reason: "it opens the console devices of Windows (CONIN$, CONOUT$), which are no files (BUILD-042)" },
    Exception { file: "src/sandbox/dacl.rs", function: "open", reason: "it opens a file or folder only for its access list (READ_CONTROL and WRITE_DAC, SEC-108), without the right to read or write what is in it" },
    Exception { file: "src/sandbox/dacl.rs", function: "shared_outside", reason: "it opens a file or folder only to ask for its names and its number of links (SEC-121, SYNC-252), and reads nothing in it" },
    Exception {
        file: "src/opener.rs",
        function: "mark_downloaded",
        reason: "it writes the NTFS stream Zone.Identifier of a file (Mark of the Web, SEC-035): a stream is no file of its own, and a rename of a temporary file would replace the file, not the stream",
    },
];

/// Every file the guard reads, from the root of the repository: `src`, the `src` of every crate
/// below `crates` (but the file crate itself, which is where the calls belong, and the test helper
/// `test-dir`), the build script and the launcher. A folder `bench` (BUILD-038) and the folders
/// `x_tests` of the submodules of `x_tests.rs` are test code.
fn source_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut roots: Vec<PathBuf> = vec![root.join("src"), root.join("build.rs"), root.join("launcher")];
    if let Ok(entries) = fs::read_dir(root.join("crates")) {
        let mut crates: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        crates.sort();
        for c in crates {
            let n = c.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if n != "shale-fsio" && n != "test-dir" {
                roots.push(c.join("src"));
            }
        }
    }
    let mut files = Vec::new();
    let mut stack = roots;
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name == "bench" || name.ends_with("_tests") {
                continue;
            }
            let mut kids: Vec<PathBuf> = fs::read_dir(&p).unwrap().flatten().map(|e| e.path()).collect();
            kids.sort();
            stack.extend(kids);
        } else if p.is_file() && p.extension().is_some_and(|x| x == "rs") {
            let rel: Vec<String> = p.strip_prefix(root).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            files.push((rel.join("/"), p));
        }
    }
    files.sort();
    files
}

/// The files that are the file module itself: where the banned calls are written once.
fn is_the_module(rel: &str) -> bool {
    rel == "src/fsutil.rs" || rel.starts_with("src/fsutil/")
}

/// The real, non-exempt uses of a banned call in the repository at `root`, as `file:line: text`,
/// and the problems of the exception list (an entry that is not needed any more).
fn scan_repository(root: &Path, exceptions: &[Exception]) -> (Vec<String>, Vec<String>) {
    let mut bad = Vec::new();
    let mut used = vec![false; exceptions.len()];
    let mut stale = Vec::new();
    let files = source_files(root);
    for (rel, path) in &files {
        if is_the_module(rel) {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = fs::read_to_string(path).unwrap();
        let mut found = hits(&name, &text);
        if found.is_empty() {
            continue;
        }
        let live = live_code(&text);
        for (n, e) in exceptions.iter().enumerate().filter(|(_, e)| e.file == rel) {
            let ranges = function_ranges(&live, e.function);
            let before = found.len();
            found.retain(|h| !ranges.iter().any(|&(from, to)| (from..to).contains(&h.offset)));
            used[n] = found.len() < before;
        }
        for h in found {
            bad.push(format!("{rel}:{}: {}", h.line, h.text));
        }
    }
    for (n, e) in exceptions.iter().enumerate() {
        if !used[n] {
            stale.push(format!("{}::{} ({}) has no banned call any more: remove it from EXCEPTIONS", e.file, e.function, e.reason));
        }
    }
    (bad, stale)
}

// spec: DATA-010
#[test]
fn no_unsafe_file_calls_outside_fsutil() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (bad, stale) = scan_repository(root, EXCEPTIONS);
    assert!(bad.is_empty(), "write user data through fsutil instead (or name a reasoned exception in guard_tests.rs):\n{}", bad.join("\n"));
    assert!(stale.is_empty(), "{}", stale.join("\n"));
    for e in EXCEPTIONS {
        assert!(!e.reason.trim().is_empty(), "{}::{} has no reason", e.file, e.function);
    }
}

// spec: DATA-010
#[test]
fn data_010_the_exception_list_is_checked_against_the_code() {
    let d = test_dir::TestDir::new("fsutil-guard");
    fs::create_dir_all(d.join("src")).unwrap();
    fs::write(d.join("src/a.rs"), "fn keep() {\n    let _ = std::fs::read(p);\n}\nfn other() {\n    let _ = std::fs::read(q);\n}\n").unwrap();
    let ex = |function| [Exception { file: "src/a.rs", function, reason: "a device" }];
    let (bad, stale) = scan_repository(&d, &ex("keep"));
    assert_eq!(bad, vec!["src/a.rs:5: let _ = std::fs::read(q);".to_string()], "only the named function is exempt");
    assert!(stale.is_empty());
    let (_, stale) = scan_repository(&d, &ex("gone"));
    assert_eq!(stale.len(), 1, "an exception for a function that is not there is reported");
    fs::write(d.join("src/a.rs"), "fn keep() {}\n").unwrap();
    let (bad, stale) = scan_repository(&d, &ex("keep"));
    assert!(bad.is_empty());
    assert_eq!(stale.len(), 1, "an exception whose function has no banned call is reported");
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALL: &str = "    let _ = std::fs::read_to_string(p);\n";

    fn lines(name: &str, text: &str) -> Vec<usize> {
        hits(name, text).iter().map(|h| h.line).collect()
    }

    // spec: DATA-010
    #[test]
    fn data_010_test_only_files_are_exempt_and_others_are_not() {
        let plain = format!("//! docs\n\nfn f() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &plain), vec![4], "a normal file is flagged");
        let inner = format!("//! docs\n#![cfg(test)]\n\nfn f() {{\n{CALL}}}\n");
        assert!(lines("a.rs", &inner).is_empty(), "#![cfg(test)] exempts the file");
        assert!(lines("a_tests.rs", &plain).is_empty(), "*_tests.rs stays exempt");
        let after = format!("fn f() {{}}\n#[cfg(test)]\nmod t {{\n{CALL}}}\n");
        assert!(lines("a.rs", &after).is_empty(), "the test module is exempt");
        let in_comment = format!("//! docs\n// #![cfg(test)]\nfn f() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &in_comment), vec![4], "in a comment it does not count");
        let in_string = format!("fn f() {{\n    let s = \"#![cfg(test)]\";\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &in_string), vec![3], "in a string it does not count");
        let later = format!("fn f() {{}}\n#![cfg(test)]\nfn g() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &later), vec![4], "after code it does not count");
    }

    // spec: DATA-010
    #[test]
    fn data_010_code_after_a_test_helper_is_real_code() {
        // the old guard stopped at the first `#[cfg(test)]` and never saw `real`
        let text = format!("#[cfg(test)]\nfn helper() {{\n{CALL}}}\n\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &text), vec![7]);
        let both = format!("#[cfg(test)]\npub(crate) fn helper() -> u8 {{\n{CALL}    1\n}}\n#[cfg(test)]\nconst K: u8 = 2;\nfn real() {{\n{CALL}}}\n#[cfg(test)]\nmod tests {{\n{CALL}}}\nfn real2() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &both), vec![9, 16]);
    }

    // spec: DATA-010
    #[test]
    fn data_010_only_the_item_of_the_attribute_is_skipped() {
        // a declaration of a test module, a use, a statement and a field each end where they end
        let decl = format!("#[cfg(test)]\nmod helpers;\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &decl), vec![4], "`mod x;` ends at the semicolon");
        let uses = format!("#[cfg(test)]\nuse std::fs::{{self, File}};\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &uses), vec![4]);
        let stmt = format!("fn real() {{\n    #[cfg(test)]\n    let _ = std::fs::read(a);\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &stmt), vec![4], "one statement is skipped, the next line is not");
        let block = format!("fn real() {{\n    #[cfg(test)]\n    {{\n{CALL}    }}\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &block), vec![6], "a block statement ends at its brace");
        let field = format!("struct S {{\n    #[cfg(test)]\n    a: Vec<u8>,\n    b: u8,\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &field), vec![7]);
        let last_field = format!("struct S {{\n    b: u8,\n    #[cfg(test)]\n    a: u8\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &last_field), vec![7], "the last field ends before the closing brace");
        let konst = format!("#[cfg(test)]\nconst A: S = S {{ x: 1 }};\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &konst), vec![4], "a const with a struct literal ends at its semicolon");
        let stacked = format!("#[cfg(test)]\n#[allow(dead_code)]\nfn helper() {{\n{CALL}}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &stacked), vec![7], "another attribute between does not matter");
        let generic = format!("#[cfg(test)]\nfn helper<A, B>(a: A, b: B) -> Vec<u8> where A: Clone, B: Clone {{\n{CALL}}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &generic), vec![6], "commas in generics and where clauses do not end a function");
        let impl_block = format!("#[cfg(test)]\nimpl S {{\n    fn a() {{\n{CALL}    }}\n    fn b() {{}}\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &impl_block), vec![9]);
    }

    // spec: DATA-010
    #[test]
    fn data_010_a_test_only_macro_call_ends_where_it_ends() {
        // #1418: a macro call with braces was no block item, so it ran on to the next `;` or `,` outside a
        // bracket, and the code in between was never looked at
        let plain = format!("#[cfg(test)]\nthread_local! {{\n    static A: u8 = 1;\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &plain), vec![6], "a macro with braces ends at its closing brace (line 6 is lost without the fix)");
        let path = format!("#[cfg(test)]\nstd::thread_local! {{\n    static A: u8 = 1;\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &path), vec![6], "also with a path (line 6 is lost without the fix)");
        let spaced = format!("#[cfg(test)]\na::b::m !\n{{\n    x\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &spaced), vec![7], "white space around the `!` does not matter (line 7 is lost without the fix)");
        let paren = format!("#[cfg(test)]\nfn_like!(a, b);\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &paren), vec![4], "a macro with parentheses ends at its semicolon");
        let paren_stmt = format!("fn real() {{\n    #[cfg(test)]\n    m!(a);\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &paren_stmt), vec![4], "a statement macro ends at its semicolon");
        let square = format!("#[cfg(test)]\nstd::m![1, 2];\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &square), vec![4], "a macro with brackets ends at its semicolon");
        let rules = format!("#[cfg(test)]\nmacro_rules! m {{\n    () => {{ 1 }};\n}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &rules), vec![6], "`macro_rules!` keeps ending at its closing brace");
        let inside = format!("#[cfg(test)]\nm! {{\n{CALL}}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &inside), vec![6], "a call inside the skipped macro is skipped, the one after it is not");
        let not_a_macro = format!("fn real(a: u8, b: u8) {{\n    #[cfg(test)]\n    a != b;\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &not_a_macro), vec![4], "`!=` is no macro call");
    }

    // spec: DATA-010
    #[test]
    fn data_010_all_test_conditions_count_and_others_do_not() {
        let all = format!("#[cfg(all(test, unix))]\nfn a() {{\n{CALL}}}\n");
        assert!(lines("a.rs", &all).is_empty());
        let all_str = format!("#[cfg(all(test, feature = \"x\"))]\nfn a() {{\n{CALL}}}\n");
        assert!(lines("a.rs", &all_str).is_empty());
        let spaced = format!("#[ cfg( test ) ]\nfn a() {{\n{CALL}}}\n");
        assert!(lines("a.rs", &spaced).is_empty());
        let not_test = format!("#[cfg(not(test))]\nfn a() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &not_test), vec![3], "code that is compiled when not testing is real code");
        let any = format!("#[cfg(any(test, debug_assertions))]\nfn a() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &any), vec![3], "a debug build is no test build");
        let unix = format!("#[cfg(unix)]\nfn a() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &unix), vec![3]);
        let cfg_attr = format!("#[cfg_attr(test, derive(Debug))]\nfn a() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &cfg_attr), vec![3]);
    }

    // spec: DATA-010
    #[test]
    fn data_010_strings_chars_raw_strings_and_comments_do_not_confuse_the_braces() {
        // a brace or a quote inside a literal must not end or extend the skipped item
        let braces = format!("#[cfg(test)]\nfn helper() {{\n    let a = \"}}\";\n    let b = '}}';\n    let c = r#\"}} \"#;\n    // }}\n    /* }} /* }} */ }} */\n{CALL}}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &braces), vec![11]);
        let quote = format!("#[cfg(test)]\nfn helper() {{\n    let a = '\"';\n    let b = \"\\\"}}\";\n    let c = '\\'';\n{CALL}}}\nfn real() {{\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &quote), vec![9], "a quote char and an escaped quote");
        let lifetime = format!("fn real<'a>(x: &'a str) -> &'a str {{\n{CALL}    x\n}}\n");
        assert_eq!(lines("a.rs", &lifetime), vec![2], "a lifetime is no char literal");
        let raw = format!("fn real() {{\n    let a = r##\"fs::write(\"## ;\n    let b = br\"fs::read(\";\n    let c = \"File::open(\";\n    // fs::copy(\n    /// OpenOptions\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &raw), vec![7], "a banned name in a string or a comment is no call");
        let word_r = format!("fn real() {{\n    let for_r = \"a\";\n    let bar = for_r;\n{CALL}}}\n");
        assert_eq!(lines("a.rs", &word_r), vec![4], "an r that ends a word does not start a raw string");
    }

    // spec: DATA-010
    #[test]
    fn data_010_the_skipper_ends_items_where_they_end() {
        let end_of = |text: &str, start: &str| {
            let m = mask(text);
            let at = text.find(start).unwrap();
            let e = item_end(&m, at);
            text[..e].chars().count()
        };
        let t = "fn a() { { } } x";
        assert_eq!(end_of(t, "fn a"), "fn a() { { } }".chars().count());
        let t = "pub(crate) async fn a() -> [u8; 3] { 1 } y";
        assert_eq!(end_of(t, "pub"), "pub(crate) async fn a() -> [u8; 3] { 1 }".chars().count());
        let t = "extern \"C\" fn a() {} y";
        assert_eq!(end_of(t, "extern"), "extern \"C\" fn a() {}".chars().count());
        let t = "const fn a() {} y";
        assert_eq!(end_of(t, "const"), "const fn a() {}".chars().count());
        let t = "static A: [u8; 2] = [1, 2]; y";
        assert_eq!(end_of(t, "static"), "static A: [u8; 2] = [1, 2];".chars().count());
        let t = "struct A(u8); y";
        assert_eq!(end_of(t, "struct"), "struct A(u8);".chars().count());
        let t = "enum E { A, B }\ny";
        assert_eq!(end_of(t, "enum"), "enum E { A, B }".chars().count());
        let t = "x: u8, y";
        assert_eq!(end_of(t, "x:"), "x: u8,".chars().count());
        let t = "std::thread_local! { static A: u8 = 1; } y";
        assert_eq!(end_of(t, "std"), "std::thread_local! { static A: u8 = 1; }".chars().count());
        let t = "m![1, 2]; y";
        assert_eq!(end_of(t, "m!"), "m![1, 2];".chars().count());
        let t = "{ a; b } y";
        assert_eq!(end_of(t, "{"), "{ a; b }".chars().count());
    }
}
