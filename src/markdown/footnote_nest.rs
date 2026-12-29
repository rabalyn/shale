//! A footnote in a footnote, for the exports that have none (EDIT-318, #1472): Word, LaTeX and Typst.
//!
//! `a[^1]`, `[^1]: x[^2] end`, `[^2]: inner words` is written `x (inner words) end` in the one footnote. An inner footnote is written **once
//! per outer footnote**: a further mark of it, or a mark that leads back to a footnote that is being written (a circle), is taken out, because
//! its words are there already. The work is bounded: at most [`MAX_DEPTH`] footnotes inside one another, [`MAX_BYTES`] of inner text for
//! one outer footnote and [`MAX_TOTAL`] for all of a text; a mark beyond that, and a mark of a footnote that holds a block (code, a list, a table), stays as characters and the
//! export warns ([`warnings`]). Never the words of a note.
//!
//! [`nested_texts`] is for the writers that write a footnote where its mark stands (LaTeX, Typst; the lines of a definition joined by spaces, as
//! `pdf::blocks::footnote_texts` has them), [`rewrite_for_pandoc`] for Word, where pandoc reads the definitions: it rewrites them in the text,
//! every line staying where it was.

use super::{fenced_code_lines, footnote_def_marker, footnote_mark_text, footnote_refs_in_line, front_matter_lines, lines_with_offsets};
use std::collections::{HashMap, HashSet};

/// How many footnotes may be written inside one another.
pub const MAX_DEPTH: usize = 16;

/// How many bytes of inner footnotes one outer footnote takes in.
pub const MAX_BYTES: usize = 64 * 1024;

/// How many bytes of inner footnotes all footnotes of a text take in together: many outer ones that use the same long inner one copy it each time.
pub const MAX_TOTAL: usize = 4 * 1024 * 1024;

/// Why a mark could not be written into the footnote it stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Held {
    /// beyond [`MAX_DEPTH`], [`MAX_BYTES`] or [`MAX_TOTAL`]
    TooMuch,
    /// the footnote holds a block (fenced code, a list, a table, a quote), which does not go on one line
    Block,
}

/// A mark that stayed as characters: in the footnote `outer`, the mark of `inner`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Left {
    pub outer: String,
    pub inner: String,
    pub why: Held,
}

/// The texts of the definitions of a note (the first definition of a label counts) and which of them hold a block.
#[derive(Clone, Debug, Default)]
struct Defs {
    texts: HashMap<String, String>,
    blocks: HashSet<String>,
}

/// The footnotes of a note with the inner ones written in, and the marks that stayed as characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nested {
    /// label → the text of the definition, its lines joined by spaces, with the inner footnotes in parentheses
    pub texts: HashMap<String, String>,
    pub left: Vec<Left>,
}

/// The footnote marks of a line that are not in a formula: what looks like one there (`$x[^2]$`) is TeX.
pub(crate) fn marks_in_line(line: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut marks = footnote_refs_in_line(line);
    if !marks.is_empty() && line.contains('$') {
        let math = super::find_math(line);
        marks.retain(|(r, _)| !math.iter().any(|m| m.range.contains(&r.start)));
    }
    marks
}

/// The state of the writing of one outer footnote.
struct Run<'a> {
    defs: &'a Defs,
    outer: String,
    /// the footnotes written into this one already, and the outer one itself: a mark of one of these is taken out
    seen: HashSet<String>,
    /// how many bytes of inner text were taken in
    added: usize,
    /// how many bytes the footnotes of the text may still take in together
    budget: &'a mut usize,
    /// a mark that stays is written so that pandoc reads it as text (`\[^1]`)
    escape: bool,
    left: Vec<Left>,
}

impl<'a> Run<'a> {
    fn new(defs: &'a Defs, outer: &str, budget: &'a mut usize, escape: bool) -> Run<'a> {
        Run { defs, outer: outer.to_string(), seen: HashSet::from([outer.to_string()]), added: 0, budget, escape, left: Vec::new() }
    }

    /// `text` with every mark written as the text of its footnote, in parentheses; `depth` footnotes are being written around it.
    fn fill(&mut self, text: &str, depth: usize) -> String {
        let marks = marks_in_line(text);
        if marks.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (range, label) in marks {
            out.push_str(&text[at..range.start]);
            at = range.end;
            let lead = !out.is_empty() && !out.ends_with(char::is_whitespace);
            let piece = self.mark(&text[range], &label, depth, lead);
            out.push_str(&piece);
        }
        out.push_str(&text[at..]);
        out
    }

    /// What the mark `whole` of `label` is written as.
    fn mark(&mut self, whole: &str, label: &str, depth: usize, lead: bool) -> String {
        let defs = self.defs;
        let Some(inner) = defs.texts.get(label) else { return self.kept(whole) };
        // its words are there already (written once, or being written: a circle)
        if self.seen.contains(label) {
            return String::new();
        }
        let why = if defs.blocks.contains(label) {
            Some(Held::Block)
        } else if depth + 1 > MAX_DEPTH || self.added + inner.len() > MAX_BYTES || inner.len() > *self.budget {
            Some(Held::TooMuch)
        } else {
            None
        };
        if let Some(why) = why {
            self.left.push(Left { outer: self.outer.clone(), inner: label.to_string(), why });
            return self.kept(whole);
        }
        self.seen.insert(label.to_string());
        self.added += inner.len();
        *self.budget -= inner.len();
        let text = self.fill(inner, depth + 1);
        let text = text.trim();
        if text.is_empty() {
            String::new()
        } else {
            format!("{}({text})", if lead { " " } else { "" })
        }
    }

    /// A mark that stays as characters.
    fn kept(&self, whole: &str) -> String {
        if self.escape {
            format!("\\{whole}")
        } else {
            whole.to_string()
        }
    }
}

/// The definitions of a note as `pdf::blocks::footnote_texts` has them: label → the first line after the label and the lines that go on with it,
/// joined by spaces. The first definition of a label counts.
pub fn raw_texts(text: &str) -> HashMap<String, String> {
    let lines = lines_with_offsets(text);
    let mut out = HashMap::new();
    for d in super::find_footnotes(text).defs {
        let first = lines[d.lines.start].1;
        let parts = std::iter::once(first[d.marker.end..].trim()).chain(lines[d.lines.start + 1..d.lines.end].iter().map(|l| l.1.trim()));
        out.entry(d.label).or_insert_with(|| parts.filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" "));
    }
    out
}

/// The footnotes of `text` with the inner ones written into the outer ones, for the writers that write a footnote where its mark stands (LaTeX,
/// Typst). A label without a definition, and a mark that stayed ([`Nested::left`]), are characters.
pub fn nested_texts(text: &str) -> Nested {
    let defs = Defs { texts: raw_texts(text), blocks: HashSet::new() };
    nested_of(&defs)
}

fn nested_of(defs: &Defs) -> Nested {
    let mut out = Nested::default();
    let mut budget = MAX_TOTAL;
    // (in the order of the labels, so that the same text gives the same output when the budget is used up)
    let mut all: Vec<(&String, &String)> = defs.texts.iter().collect();
    all.sort();
    for (label, raw) in all {
        let mut run = Run::new(defs, label, &mut budget, false);
        out.texts.insert(label.clone(), run.fill(raw, 0).trim().to_string());
        out.left.append(&mut run.left);
    }
    out.left.sort();
    out
}

/// What an export says about the marks that stayed: the note, the two labels, never the words.
pub fn warnings(name: &str, left: &[Left]) -> Vec<String> {
    left.iter()
        .map(|l| {
            let why = match l.why {
                Held::TooMuch => "too many footnotes inside one another, or too long",
                Held::Block => "it holds a block (code, a list or a table), which does not go on one line",
            };
            format!("“{name}”: footnote “{}” is not written into footnote “{}” ({why}); its mark stays as characters", footnote_mark_text(&l.inner), footnote_mark_text(&l.outer))
        })
        .collect()
}

// ------------------------------------------------------------------ Word: the definitions as pandoc reads them

/// Whether a line is indented as a continuation of a paragraph: two spaces or a tab.
fn indented(line: &str) -> bool {
    line.starts_with("  ") || line.starts_with('\t')
}

/// Whether a line, not indented, starts a block of its own and so ends a paragraph before it.
fn starts_block(line: &str) -> bool {
    let t = line.trim_end();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    footnote_def_marker(t).is_some()
        || t.starts_with(['#', '>', '|'])
        || t.starts_with("```")
        || t.starts_with("~~~")
        // the end (or the start) of a callout as pandoc's fenced div, and a comment line that the Word export keeps for its lists
        || t.starts_with(":::")
        || t.starts_with("<!--")
        || t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("+ ")
        || t == "---"
        || t == "***"
        || t == "___"
        || (digits > 0 && digits < 10 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")))
}

/// Where the text of a definition starts in its first line: after up to three spaces, quote marks and a list marker, and then the `[^label]:`.
/// The label, the byte where its text starts, and whether anything stood before the marker (a quote or a list: its lines are not indented the same way).
pub(super) fn definition_start(line: &str) -> Option<(String, usize, bool)> {
    let mut p = line.len() - line.trim_start_matches(' ').len();
    if p > 3 {
        return None;
    }
    let mut quoted = false;
    while line[p..].starts_with('>') {
        quoted = true;
        p += 1;
        if line[p..].starts_with(' ') {
            p += 1;
        }
    }
    let rest = &line[p..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        2
    } else if digits > 0 && digits < 10 && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
        digits + 2
    } else {
        0
    };
    p += marker;
    p += line[p..].len() - line[p..].trim_start_matches(' ').len();
    let (label, range) = footnote_def_marker(&line[p..])?;
    Some((label, p + range.end, quoted || marker > 0))
}

/// A definition as pandoc reads it.
struct PandocDef {
    label: String,
    /// its lines (end excluded)
    lines: std::ops::Range<usize>,
    /// where the text starts in its first line, and in each of the others (the quote marks or the indentation before it)
    starts: Vec<usize>,
    block: bool,
}

/// How many bytes of a continuation line are before its text: the quote marks and a space for a definition in a quote, none otherwise.
fn continuation_start(line: &str, prefixed: bool) -> usize {
    if !prefixed {
        return 0;
    }
    let lead = line.len() - line.trim_start_matches(' ').len();
    let mut p = lead;
    while line[p..].starts_with('>') {
        p += 1;
        if line[p..].starts_with(' ') {
            p += 1;
        }
    }
    p
}

/// The definitions of `lines` as pandoc reads them (and only code outside fences): a definition goes on with the lines after it that are
/// not a block of their own (a paragraph goes on, also with a line that is not indented), and, after blank lines, with indented ones (4 spaces
/// or a tab). A definition in a quote or a list goes on with the lines that carry the same quote marks or are indented.
fn pandoc_defs(lines: &[&str], fenced: &[bool], from: usize) -> Vec<PandocDef> {
    let mut out = Vec::new();
    let mut i = from;
    while i < lines.len() {
        let line = lines[i].trim_end_matches('\r');
        let Some((label, body, prefixed)) = (!fenced[i]).then(|| definition_start(line)).flatten() else {
            i += 1;
            continue;
        };
        let quoted = line.trim_start_matches(' ').starts_with('>');
        let mut starts = vec![body];
        let mut j = i + 1;
        while j < lines.len() {
            let l = lines[j].trim_end_matches('\r');
            if l.trim().is_empty() {
                // blank lines belong to the definition when a line indented by 4 spaces follows them (not for a definition in a quote or a list)
                let k = (j..lines.len()).find(|k| !lines[*k].trim().is_empty());
                match k {
                    Some(k) if !prefixed && (lines[k].starts_with("    ") || lines[k].starts_with('\t')) => {
                        starts.resize(starts.len() + k + 1 - j, 0);
                        j = k + 1;
                    }
                    _ => break,
                }
            } else if prefixed {
                let continues = if quoted { l.trim_start_matches(' ').starts_with('>') } else { indented(l) };
                if !continues {
                    break;
                }
                starts.push(continuation_start(l, quoted));
                j += 1;
            } else if !indented(l) && starts_block(l) {
                break;
            } else {
                starts.push(0);
                j += 1;
            }
        }
        // a block inside the definition: fenced code, a list, a table, a quote, a heading or code indented by 8 spaces
        let block = (i..j).zip(&starts).any(|(n, s)| {
            let l = lines[n].trim_end_matches('\r');
            fenced[n] || starts_block(l.get(*s..).unwrap_or("").trim_start()) || l.starts_with("        ") || l.starts_with("\t\t")
        });
        out.push(PandocDef { label, lines: i..j, starts, block });
        i = j;
    }
    out
}

/// The text of `def`: its lines after the marker, trimmed, those that are not empty joined by spaces.
fn def_text(def: &PandocDef, lines: &[&str]) -> String {
    (def.lines.clone()).zip(&def.starts).map(|(n, s)| lines[n].trim_end_matches('\r').get(*s..).unwrap_or("").trim().to_string()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The text pandoc reads (the Word export) with the footnotes inside footnotes written into the outer ones (EDIT-318): in each definition a mark
/// that has a definition becomes the text of that one in parentheses, and a mark that stays (a label without a definition, a footnote that holds a
/// block, one beyond the limits) is written `\[^label]`, which pandoc reads as characters (it makes a mark inside a definition an empty text,
/// so the words would be lost without a word). **Every line stays where it was**, the lines of a text with CRLF keep their ends. The extent of a
/// definition is pandoc's, not Shale's. Fenced code and the front matter are not read. The warnings name `name`, the labels and never a word.
pub fn rewrite_for_pandoc(text: &str, name: &str) -> (String, Vec<String>) {
    if !text.contains("[^") {
        return (text.to_string(), Vec::new());
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let fenced = fenced_code_lines(text);
    let fenced: Vec<bool> = (0..lines.len()).map(|i| fenced.get(i).copied().unwrap_or(false)).collect();
    let found = pandoc_defs(&lines, &fenced, front_matter_lines(text));
    let mut defs = Defs::default();
    for d in &found {
        if !defs.texts.contains_key(&d.label) {
            defs.texts.insert(d.label.clone(), def_text(d, &lines));
            if d.block {
                defs.blocks.insert(d.label.clone());
            }
        }
    }
    let mut new: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut left = Vec::new();
    let mut budget = MAX_TOTAL;
    for d in &found {
        let mut run = Run::new(&defs, &d.label, &mut budget, true);
        for (n, s) in d.lines.clone().zip(&d.starts) {
            let line = lines[n];
            let cut = (*s).min(line.len());
            if fenced[n] || !line.is_char_boundary(cut) || !line[cut..].contains("[^") {
                continue;
            }
            let end = line.trim_end_matches('\r').len();
            new[n] = format!("{}{}{}", &line[..cut], run.fill(&line[cut..end], 0), &line[end..]);
        }
        left.append(&mut run.left);
    }
    left.sort();
    left.dedup();
    (new.join("\n"), warnings(name, &left))
}
