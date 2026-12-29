//! The reading of a Rust source file that the repository's rule tests share (`tests/rs_scan/mod.rs`
//! and the tests that look at lines of code): comments and strings blanked ([`strip`]) and the test
//! items cut out ([`cut_tests`]). Plain `std` only, and every function here is used by [`cut_tests`]
//! or by `tests/rs_scan/mod.rs`, so a test that includes only this file has no dead code.

pub fn is_ident(c: char) -> bool {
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
pub fn matching(c: &[char], open: usize) -> usize {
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

/// Is this attribute text (`#[...]`) the one of a test-only item?
pub fn is_test_attr(attr: &str) -> bool {
    let inner: String = attr.chars().filter(|ch| !ch.is_whitespace()).collect();
    inner == "#[cfg(test)]" || inner.starts_with("#[cfg(all(test,")
}

/// For every character of stripped text whether it stays: `false` for the items that only exist in a
/// test build (`#[cfg(test)] mod tests { .. }`, a `#[cfg(test)] fn`, `use`, `const`, ...); a file that
/// has `#![cfg(test)]` keeps nothing.
fn keep_flags(stripped: &str) -> Vec<bool> {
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
                return vec![false; c.len()];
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
    keep
}

/// The text of a source file with every test item blanked (the characters become spaces, new lines
/// stay, so a character keeps its line). With `blank_text` the comments and the insides of strings
/// are blanked too ([`strip`]): what the structural scans read. Without it they stay as written, for
/// a rule that looks at lines of code or inside a string (`Command::new("sh")`). The test items are
/// found on the stripped text, so what a string or a comment holds never ends or starts one.
pub fn cut_tests(src: &str, blank_text: bool) -> String {
    let stripped = strip(src);
    let keep = keep_flags(&stripped);
    let text = if blank_text { stripped.as_str() } else { src };
    text.chars().zip(&keep).map(|(ch, &kept)| if kept || ch == '\n' { ch } else { ' ' }).collect()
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
