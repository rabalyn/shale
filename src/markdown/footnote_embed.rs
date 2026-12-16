//! The footnotes of an embedded note in the exports (EDIT-320, #1493): `![[E]]` writes the text of `E` into the text of its host, and the labels of
//! the two notes (`[^1]` is in most notes) would clash. The labels of the embedded text, marks and definitions, become `shale-embed-<n>-<label>`,
//! `n` unique in the whole expansion; one that has the prefix already (a note embedded in an embedded note) is not renamed again. A mark that has
//! no definition in its own note is written `[label]`, so that it never takes the definition of the host. `![[E#Heading]]` and `![[E#^block]]` bring
//! with them the definitions that the section uses, also through other definitions, and that stand outside it. Marks in code stay as they are.
//! [`super::footnote_mark_text`] shows a label without the prefix, so the built-in PDF prints `1` for `shale-embed-3-1`.

use super::{fenced_code_lines, find_footnotes, footnote_def_marker, footnote_refs_in_line, front_matter_lines, lines_with_offsets, Footnotes};
use std::collections::HashSet;
use std::ops::Range;

/// The start of the label of a footnote of an embedded note: `shale-embed-<n>-<label>`.
pub const EMBED_LABEL_PREFIX: &str = "shale-embed-";

/// The label of an embedded note's footnote without the prefix and the number, none for a label that has no prefix.
pub fn embed_label_parts(label: &str) -> Option<&str> {
    let rest = label.strip_prefix(EMBED_LABEL_PREFIX)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0 && rest[digits..].starts_with('-') && rest.len() > digits + 1).then(|| &rest[digits + 1..])
}

/// The labels of the footnote marks in `text`, in order: not in inline code, fenced code or the front matter.
fn marks_of(text: &str) -> Vec<String> {
    if !text.contains("[^") {
        return Vec::new();
    }
    let fenced = fenced_code_lines(text);
    let front = front_matter_lines(text);
    let mut out = Vec::new();
    for (i, (_, line)) in lines_with_offsets(text).into_iter().enumerate() {
        if i >= front && !fenced.get(i).copied().unwrap_or(false) {
            out.extend(footnote_refs_in_line(line).into_iter().map(|(_, label)| label));
        }
    }
    out
}

/// `shown` with the definitions after it that it uses (also through other definitions) and that `whole` defines outside it.
fn with_outside_definitions(whole: &str, note: &Footnotes, shown: &str) -> String {
    let inside: HashSet<String> = find_footnotes(shown).defs.into_iter().map(|d| d.label).collect();
    let lines = lines_with_offsets(whole);
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: Vec<String> = marks_of(shown);
    queue.reverse();
    let mut extra: Vec<String> = Vec::new();
    while let Some(label) = queue.pop() {
        if inside.contains(&label) || !seen.insert(label.clone()) {
            continue;
        }
        let Some(d) = note.def(&label) else { continue };
        let text = lines[d.lines.clone()].iter().map(|l| l.1).collect::<Vec<_>>().join("\n");
        let mut more = marks_of(&text);
        more.reverse();
        queue.extend(more);
        extra.push(text);
    }
    if extra.is_empty() {
        shown.to_string()
    } else {
        format!("{shown}\n\n{}", extra.join("\n\n"))
    }
}

/// The label with the prefix of embed `n`, unless it has one.
fn prefixed(label: &str, n: usize) -> String {
    if embed_label_parts(label).is_some() {
        label.to_string()
    } else {
        format!("{EMBED_LABEL_PREFIX}{n}-{label}")
    }
}

/// One line with its definition marker and its marks renamed.
fn rename_line(line: &str, defined: &HashSet<String>, n: usize) -> String {
    let mut changes: Vec<(Range<usize>, String)> = Vec::new();
    if let Some((label, range)) = footnote_def_marker(line) {
        changes.push((range, format!("[^{}]:", prefixed(&label, n))));
    }
    for (range, label) in footnote_refs_in_line(line) {
        let new = if embed_label_parts(&label).is_some() || defined.contains(&label) { format!("[^{}]", prefixed(&label, n)) } else { format!("[{label}]") };
        changes.push((range, new));
    }
    changes.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = line.to_string();
    for (range, new) in changes {
        out.replace_range(range, &new);
    }
    out
}

/// `shown`, the text of an embedded note (all of it, or `section`: a part of `whole`, the note's text) written as footnotes of embed number `n`:
/// the labels renamed, the definitions that a section uses and that stand outside it added after it. The same text when it has no mark.
pub fn for_embed(whole: &str, shown: &str, section: bool, n: usize) -> String {
    if !shown.contains("[^") {
        return shown.to_string();
    }
    let note = find_footnotes(whole);
    let defined: HashSet<String> = note.defs.iter().map(|d| d.label.clone()).collect();
    let text = if section { with_outside_definitions(whole, &note, shown) } else { shown.to_string() };
    let fenced = fenced_code_lines(&text);
    let front = front_matter_lines(&text);
    let lines: Vec<String> = text.split('\n').enumerate().map(|(i, line)| if i < front || fenced.get(i).copied().unwrap_or(false) || !line.contains("[^") { line.to_string() } else { rename_line(line, &defined, n) }).collect();
    lines.join("\n")
}
