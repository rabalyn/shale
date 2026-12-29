//! Footnote definitions that nothing uses (EDIT-319, #1472): Word, LaTeX, Typst and the website write a definition only where a mark leads to it, so
//! one that no mark reaches is not in the output. This finds them, with their lines, for the notices of the exports ([`super::export_prep::check_footnotes`]).
//!
//! "Used" means reachable from the text outside the definitions: a definition that only an unused one uses is unused too. A mark in code
//! or in the front matter does not count (`find_footnotes` reads none), nor one in a comment (the callers take the comments out first), a mark inside an inline footnote `^[text]` does. A label that a note defines twice
//! has its first definition counted by every export (pandoc and Goldmark were run by hand to check it): the others are unused.

use super::{find_footnotes, footnote_refs_in_line, lines_with_offsets};
use std::collections::HashMap;

/// A definition that no mark uses: its label and the 0-based line of its first line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unused {
    pub label: String,
    pub line: usize,
}

/// The definitions of `text` that no mark uses, in the order of the text.
pub fn unused(text: &str) -> Vec<Unused> {
    unused_where(text, &|_| false)
}

/// [`unused`], not counting the marks at the byte offsets for which `skip` is true (the website does not read a mark inside an HTML block).
pub fn unused_where(text: &str, skip: &dyn Fn(usize) -> bool) -> Vec<Unused> {
    if !text.contains("]:") {
        return Vec::new();
    }
    let notes = find_footnotes(text);
    if notes.defs.is_empty() {
        return Vec::new();
    }
    let lines = lines_with_offsets(text);
    let mut def_of_line: Vec<Option<usize>> = vec![None; lines.len()];
    let mut first: HashMap<&str, usize> = HashMap::new();
    for (i, d) in notes.defs.iter().enumerate() {
        for l in d.lines.clone() {
            if let Some(slot) = def_of_line.get_mut(l) {
                *slot = Some(i);
            }
        }
        first.entry(d.label.as_str()).or_insert(i);
    }
    // the marks inside each definition, and the marks of the text outside the definitions (the roots)
    let mut inside: Vec<Vec<String>> = vec![Vec::new(); notes.defs.len()];
    let mut queue: Vec<String> = Vec::new();
    for r in &notes.refs {
        if skip(lines[r.line].0 + r.range.start) {
            continue;
        }
        match def_of_line.get(r.line).copied().flatten() {
            Some(di) => inside[di].push(r.label.clone()),
            None => queue.push(r.label.clone()),
        }
    }
    // (a mark inside an inline footnote is a mark of the text: the footnote becomes a definition that is used)
    for n in &notes.inline {
        let (start, line) = lines[n.line];
        for (range, label) in footnote_refs_in_line(&line[n.text.clone()]) {
            if !skip(start + n.text.start + range.start) {
                queue.push(label);
            }
        }
    }
    let mut used = vec![false; notes.defs.len()];
    while let Some(label) = queue.pop() {
        let Some(&di) = first.get(label.as_str()) else { continue };
        if !used[di] {
            used[di] = true;
            queue.extend(inside[di].iter().cloned());
        }
    }
    notes.defs.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, d)| Unused { label: d.label.clone(), line: d.lines.start }).collect()
}
