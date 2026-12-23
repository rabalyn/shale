//! No text a person sees names a spec ID (DEV-123, #1094): a rule ID is for the specs, the code comments and the test names. The labels and
//! helps of the add-ons' manifests and every string literal of the non-test Rust code are scanned; a string that is never shown is allowed
//! only in `ALLOWED`, with its reason.

use std::fs;
use std::path::{Path, PathBuf};

/// Files whose string literals are never shown to a person, with the reason. Keep it short: a string that is shown is reworded instead.
const ALLOWED: &[(&str, &str)] = &[("src/data_usage/sources.rs", "the `Point` texts say why a source has no row; only the coverage test of USE-031 reads them, no window draws them")];

/// Whether `s` holds a spec ID: two to eight capital letters, a hyphen and three digits (`ZAM-032`), or `ADR-` and four digits, not part
/// of a longer word. The names of digests and instruction sets that look alike (`SHA-256`, `AVX-512`) are no rule IDs.
fn spec_id_in(s: &str) -> Option<String> {
    const NOT_IDS: [&str; 6] = ["SHA-256", "SHA-512", "SHA-384", "AVX-512", "UTF-8", "ISO-8859"];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_uppercase() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_uppercase() {
                j += 1;
            }
            let letters = j - i;
            if b.get(j) == Some(&b'-') {
                let digits = b[j + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
                let end = j + 1 + digits;
                let after_ok = b.get(end).is_none_or(|c| !c.is_ascii_alphanumeric());
                let shape = (2..=8).contains(&letters) && digits == 3 || &s[i..j] == "ADR" && digits == 4;
                if shape && after_ok && !NOT_IDS.contains(&&s[i..end]) {
                    return Some(s[i..end].to_string());
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

/// A piece of Rust source: a string literal (with its line) or any other character.
enum Tok {
    Str(usize, String),
    Other(char),
}

/// The tokens of `src` without its comments: string literals (plain, raw and byte) whole, characters one by one.
fn tokens(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut out) = (0, 1, Vec::new());
    while i < c.len() {
        let ch = c[i];
        let next = c.get(i + 1).copied();
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch == '/' && next == Some('/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && next == Some('*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    line += usize::from(c[i] == '\n');
                    i += 1;
                }
            }
        } else if ch == '"' || ((ch == 'r' || ch == 'b') && raw_or_byte_start(&c, i, ch)) {
            let start_line = line;
            let (mut j, mut hashes) = (i, 0);
            let raw = ch == 'r' || (ch == 'b' && c.get(i + 1) == Some(&'r'));
            while c[j] != '"' {
                hashes += usize::from(c[j] == '#');
                j += 1;
            }
            j += 1;
            let mut text = String::new();
            while j < c.len() {
                if !raw && c[j] == '\\' {
                    text.push(c[j]);
                    line += usize::from(c.get(j + 1) == Some(&'\n'));
                    text.extend(c.get(j + 1));
                    j += 2;
                } else if c[j] == '"' && (0..hashes).all(|k| c.get(j + 1 + k) == Some(&'#')) {
                    j += 1 + hashes;
                    break;
                } else {
                    line += usize::from(c[j] == '\n');
                    text.push(c[j]);
                    j += 1;
                }
            }
            out.push(Tok::Str(start_line, text));
            i = j;
        } else if ch == '\'' {
            // a character literal ('a', '\n', '"') or a lifetime ('a)
            let literal_end = if next == Some('\\') {
                c[i + 2..].iter().position(|x| *x == '\'').map(|p| i + 2 + p)
            } else if c.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match literal_end {
                Some(end) => i = end + 1,
                None => {
                    out.push(Tok::Other(ch));
                    i += 1;
                }
            }
        } else {
            out.push(Tok::Other(ch));
            i += 1;
        }
    }
    out
}

/// Whether `c[i]` (`r` or `b`) starts a raw or byte string and is not the end of a longer word.
fn raw_or_byte_start(c: &[char], i: usize, ch: char) -> bool {
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_') {
        return false;
    }
    let mut j = i + 1;
    if ch == 'b' && c.get(j) == Some(&'r') {
        j += 1;
    }
    if ch == 'b' && c.get(i + 1) == Some(&'"') {
        return true;
    }
    while c.get(j) == Some(&'#') {
        j += 1;
    }
    c.get(j) == Some(&'"') && (ch == 'r' || c.get(i + 1) == Some(&'r'))
}

/// The tokens that are not test code: an item that follows `#[cfg(test)]` (a module, a function, an impl) is left out.
fn without_tests(toks: Vec<Tok>) -> Vec<Tok> {
    let marker: Vec<char> = "#[cfg(test)]".chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let starts_here = matches!(toks[i], Tok::Other('#')) && {
            let spaced: Vec<char> = toks[i..].iter().map_while(|t| if let Tok::Other(c) = t { Some(*c) } else { None }).filter(|c| !c.is_whitespace()).take(marker.len()).collect();
            spaced == marker
        };
        if !starts_here {
            match &toks[i] {
                Tok::Str(l, s) => out.push(Tok::Str(*l, s.clone())),
                Tok::Other(c) => out.push(Tok::Other(*c)),
            }
            i += 1;
            continue;
        }
        // skip the attribute, then the item: up to a `;` or through the braces that follow
        let mut seen = 0;
        while seen < marker.len() {
            if let Tok::Other(c) = &toks[i] {
                seen += usize::from(!c.is_whitespace());
            }
            i += 1;
        }
        let mut depth = 0;
        while i < toks.len() {
            match &toks[i] {
                Tok::Other('{') => depth += 1,
                Tok::Other('}') => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                Tok::Other(';') if depth == 0 => {
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
    }
    out
}

/// The string literals of a Rust source that is not test code, with their lines.
fn literals(src: &str) -> Vec<(usize, String)> {
    without_tests(tokens(src)).into_iter().filter_map(|t| if let Tok::Str(l, s) = t { Some((l, s)) } else { None }).collect()
}

/// The `label` and `help` values of a manifest, with their lines (the text between the quotes of a line `label = "…"`).
fn manifest_texts(text: &str) -> Vec<(usize, String)> {
    text.lines()
        .enumerate()
        .filter_map(|(n, l)| {
            let (key, value) = l.split_once('=')?;
            (["label", "help"].contains(&key.trim())).then(|| (n + 1, value.trim().trim_matches('"').to_string()))
        })
        .collect()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if p.is_dir() {
            if !name.ends_with("_tests") && !["tests", "testdata", "target", "golden", "vendor"].contains(&name.as_str()) {
                walk(&p, out);
            }
        } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") && !["tests.rs", "testkit.rs"].contains(&name.as_str()) {
            out.push(p);
        }
    }
}

/// Every place a visible text names a spec ID: `file:line: ID in "text"`.
fn findings(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut sources = Vec::new();
    walk(&root.join("src"), &mut sources);
    if let Ok(rd) = fs::read_dir(root.join("crates")) {
        for e in rd.flatten() {
            walk(&e.path().join("src"), &mut sources);
            if let Ok(text) = fs::read_to_string(e.path().join("manifest.toml")) {
                let rel = format!("crates/{}/manifest.toml", e.file_name().to_string_lossy());
                found.extend(manifest_texts(&text).into_iter().filter_map(|(l, t)| spec_id_in(&t).map(|id| format!("{rel}:{l}: {id} in {t:?}"))));
            }
        }
    }
    for p in sources {
        let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if ALLOWED.iter().any(|(f, _)| *f == rel) {
            continue;
        }
        let Ok(src) = fs::read_to_string(&p) else { continue };
        found.extend(literals(&src).into_iter().filter_map(|(l, t)| spec_id_in(&t).map(|id| format!("{rel}:{l}: {id} in {:?}", t.chars().take(100).collect::<String>()))));
    }
    found.sort();
    found
}

// spec: DEV-123
#[test]
fn dev_123_no_text_a_person_sees_names_a_spec_id() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found = findings(root);
    assert!(found.is_empty(), "a text that a person sees names a spec ID; word the sentence so it stands without it:\n{}", found.join("\n"));
    for (file, reason) in ALLOWED {
        assert!(root.join(file).is_file() && !reason.is_empty(), "the allowed file {file} is there and has its reason");
    }
}

// spec: DEV-123
#[test]
fn dev_123_the_scan_finds_an_id_in_a_label_and_in_a_string_and_leaves_comments_and_tests() {
    assert_eq!(spec_id_in("A first sync asks first (ZAM-031). 0 never asks.").as_deref(), Some("ZAM-031"));
    assert_eq!(spec_id_in("see ADR-0018").as_deref(), Some("ADR-0018"));
    for none in ["SHA-256 checksum", "AVX-512", "a ZAM-0314 text", "xZAM-031", "zam-031", "ZAM-31", "A-123", "UTF-8"] {
        assert_eq!(spec_id_in(none), None, "{none}");
    }
    let manifest = "label = \"Look back days\"\nhelp = \"looks back (ZAM-032).\"\n# a comment (ZAM-001)\nid = \"EXT-104\"\n";
    let texts = manifest_texts(manifest);
    assert_eq!(texts, [(1, "Look back days".to_string()), (2, "looks back (ZAM-032).".to_string())], "only the label and the help are read, not the comments and ids");
    assert_eq!(texts.iter().filter(|(_, t)| spec_id_in(t).is_some()).count(), 1);
    let src = r##"
// a comment names ZAM-001 and "ZAM-002"
/* "ZAM-003" */
fn shown() -> &'static str { "wait (ZAM-049)" }
const RAW: &str = r#"raw "quoted" EXT-115"#;
const CHAR: char = '"';
const CLEAN: &str = "nothing here";
/// doc ZAM-010
#[cfg(test)]
mod tests {
    fn t() { assert!(x, "test text ZAM-004"); }
}
"##;
    let got: Vec<(usize, String)> = literals(src).into_iter().filter(|(_, s)| spec_id_in(s).is_some()).collect();
    assert_eq!(got, [(4, "wait (ZAM-049)".to_string()), (5, "raw \"quoted\" EXT-115".to_string())], "comments, test modules and character literals are left out: {got:?}");
    let helper = "#[cfg(test)]\nfn helper() -> &'static str { \"ZAM-005\" }\nfn shown() -> &'static str { \"ZAM-006\" }\n";
    assert_eq!(literals(helper), [(3, "ZAM-006".to_string())], "a test function is left out and the next item is not");
}
