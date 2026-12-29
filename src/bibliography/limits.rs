//! What a `.bib` file may be before it is parsed (SEC-045, DEV-061). The `biblatex` crate expands `@string` the
//! way it is written, so a few lines that each name the one above twice make a text of gigabytes, and it reads
//! `{}` by calling itself and by cutting strings again, so a deep nesting takes quadratic time. [`refusal`] looks at
//! the text once, in linear time and with saturating numbers, and says why a file is not read.

use crate::limits::{MAX_BIB_BRACE_DEPTH, MAX_BIB_FILE_BYTES, MAX_BIB_STRING_BYTES, MAX_BIB_STRING_TOTAL};
use std::collections::HashMap;

/// A reason (a sentence for the person) why the file is not parsed, or `None`.
pub fn refusal(src: &str) -> Option<String> {
    if src.len() > MAX_BIB_FILE_BYTES {
        return Some("is too large to read as a bibliography".to_string());
    }
    if brace_depth(src) > MAX_BIB_BRACE_DEPTH {
        return Some("has braces nested too deeply".to_string());
    }
    expansion_problem(src)
}

/// The deepest `{}` nesting of the text (a `\{` or `\}` is no brace).
fn brace_depth(src: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let mut bytes = src.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'\\' => {
                bytes.next();
            }
            b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn is_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || b"\"#%'(),={}@\\".contains(&b)
}

/// The words of the text: the runs that hold no delimiter of BibTeX.
pub fn words(src: &str) -> impl Iterator<Item = &str> {
    src.split(|c: char| c.is_ascii() && is_delim(c as u8)).filter(|w| !w.is_empty())
}

/// The name of an `@string{name = ...}` piece, in lower case.
pub fn string_name(piece: &str) -> Option<String> {
    let rest = piece.get(1..)?;
    let rest = rest.get(6..).filter(|_| rest.get(..6).is_some_and(|w| w.eq_ignore_ascii_case("string")))?;
    let rest = rest.trim_start().strip_prefix(['{', '('])?;
    let name = rest.trim_start().split(|c: char| c.is_whitespace() || c == '=').next()?;
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// Walk the `@string` definitions with the length each expands to; `Some(reason)` when one is longer than
/// [`MAX_BIB_STRING_BYTES`] or the uses of the strings, all together, are longer than [`MAX_BIB_STRING_TOTAL`].
fn expansion_problem(src: &str) -> Option<String> {
    let bytes = src.as_bytes();
    let mut lens: HashMap<String, u64> = HashMap::new();
    let mut at = 0;
    while let Some(found) = src[at..].find('@') {
        let start = at + found + 1;
        at = start;
        if !bytes.get(start..start + 6).is_some_and(|w| w.eq_ignore_ascii_case(b"string")) {
            continue;
        }
        let mut i = start + 6;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let close = match bytes.get(i) {
            Some(b'{') => b'}',
            Some(b'(') => b')',
            _ => continue,
        };
        i += 1;
        // one or more `name = value # value`, separated by commas, up to the closing delimiter
        loop {
            while bytes.get(i).is_some_and(|&b| b.is_ascii_whitespace() || b == b',') {
                i += 1;
            }
            let name_start = i;
            while bytes.get(i).is_some_and(|&b| !is_delim(b)) {
                i += 1;
            }
            let name = src[name_start..i].to_ascii_lowercase();
            while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1;
            }
            if name.is_empty() || bytes.get(i) != Some(&b'=') {
                break;
            }
            i += 1;
            let (len, end) = value_len(src, i, &lens, close);
            i = end;
            if len > MAX_BIB_STRING_BYTES {
                return Some("has a @string that expands to too much text".to_string());
            }
            lens.insert(name, len);
        }
        at = i.max(at);
    }
    if lens.is_empty() {
        return None;
    }
    // every use of a string anywhere counts with the text it expands to
    let mut total = src.len() as u64;
    for w in words(src) {
        if w.len() <= 64 {
            if let Some(len) = lens.get(&w.to_ascii_lowercase()) {
                total = total.saturating_add(*len);
            }
        }
    }
    (total > MAX_BIB_STRING_TOTAL).then(|| "has @string expansions that add up to too much text".to_string())
}

/// The length of `part # part # ...` that starts at `from`, and where it ends (before `,` or the closing delimiter).
fn value_len(src: &str, from: usize, lens: &HashMap<String, u64>, close: u8) -> (u64, usize) {
    let bytes = src.as_bytes();
    let (mut total, mut i) = (0u64, from);
    loop {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match bytes.get(i) {
            Some(b'{') => {
                let (mut depth, start) = (0usize, i);
                while let Some(&b) = bytes.get(i) {
                    match b {
                        b'\\' => i += 1,
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                total = total.saturating_add(i.saturating_sub(start) as u64);
                i += 1;
            }
            Some(b'"') => {
                let (mut depth, start) = (0usize, i + 1);
                i += 1;
                while let Some(&b) = bytes.get(i) {
                    match b {
                        b'\\' => i += 1,
                        b'{' => depth += 1,
                        b'}' => depth = depth.saturating_sub(1),
                        b'"' if depth == 0 => break,
                        _ => {}
                    }
                    i += 1;
                }
                total = total.saturating_add(i.saturating_sub(start) as u64);
                i += 1;
            }
            Some(&b) if b != close && b != b',' => {
                let start = i;
                while bytes.get(i).is_some_and(|&b| !is_delim(b)) {
                    i += 1;
                }
                if i == start {
                    return (total, i);
                }
                let word = src[start..i].to_ascii_lowercase();
                total = total.saturating_add(lens.get(&word).copied().unwrap_or(word.len() as u64));
            }
            _ => return (total, i),
        }
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'#') {
            i += 1;
        } else {
            return (total, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doubling(levels: usize) -> String {
        let mut s = String::from("@string{s0 = {0123456789}}\n");
        for n in 1..=levels {
            s.push_str(&format!("@string{{s{n} = s{} # s{}}}\n", n - 1, n - 1));
        }
        s.push_str(&format!("@misc{{k, title = s{levels}}}\n"));
        s
    }

    // spec: SEC-045
    #[test]
    fn sec_045_a_chain_of_strings_that_double_is_refused_before_it_is_expanded() {
        let src = doubling(40);
        assert!(src.len() < 4000);
        assert!(refusal(&src).is_some_and(|r| r.contains("@string")));
        assert!(crate::bibliography::reader::parse(&src).entries.is_empty());
        assert!(refusal(&doubling(5)).is_none(), "a short chain is fine");
        assert_eq!(crate::bibliography::reader::parse(&doubling(5)).entries.len(), 1);
    }

    // spec: SEC-045
    #[test]
    fn sec_045_many_uses_of_a_big_string_are_refused_by_their_total() {
        let mut src = String::from("@string{big = ");
        src.push('{');
        src.push_str(&"x".repeat(900_000));
        src.push_str("}}\n");
        assert!(refusal(&src).is_none(), "one string under the cap is fine");
        for n in 0..40 {
            src.push_str(&format!("@misc{{k{n}, title = big}}\n"));
        }
        assert!(refusal(&src).is_some_and(|r| r.contains("add up")));
    }

    // spec: SEC-045
    #[test]
    fn sec_045_deep_braces_and_a_big_file_are_refused_and_escaped_braces_are_not_counted() {
        let deep = format!("@misc{{k, title = {}x{}}}", "{".repeat(300), "}".repeat(300));
        assert!(refusal(&deep).is_some_and(|r| r.contains("braces")));
        let started = std::time::Instant::now();
        let very_deep = format!("@misc{{k, title = {}", "{".repeat(1_000_000));
        assert!(refusal(&very_deep).is_some());
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "a guard against a hang (DEV-130)");
        let escaped = format!("@misc{{k, title = {{{}}}}}", "\\{".repeat(300));
        assert!(refusal(&escaped).is_none());
        assert!(refusal(&"%".repeat(MAX_BIB_FILE_BYTES + 1)).is_some_and(|r| r.contains("too large")));
    }

    // spec: SEC-045
    #[test]
    fn sec_045_the_name_of_a_string_piece_is_read() {
        assert_eq!(string_name("@STRING{Me = {x}}").as_deref(), Some("me"));
        assert_eq!(string_name("@string ( a=\"b\" )").as_deref(), Some("a"));
        assert_eq!(string_name("@misc{k}"), None);
    }
}
