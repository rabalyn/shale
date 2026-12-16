//! What the tree of a note leaves out of its footnotes, told in the warnings of a push (ADDON-045, #1496): a definition that nothing uses is not in the tree
//! (`sink_doc` holds the footnotes that a mark reaches), and a footnote mark inside a footnote is one a sink may leave out (the XWiki writer does, a footnote holds no
//! footnote there). The tree and the page text are not changed: this is a notice, and it names the footnote and its line, never a word of it.
//!
//! It reads the gated text (EXT-159), so a mark or a definition inside a comment or a version of the person is none. The line is the line of the note as it is stored
//! ([`super::stripped::comment_free_lines`]): when the gate and that text do not agree on how many definitions a label has, no line is named, a missing line being better
//! than a wrong one. An inline footnote `^[…]` is characters in the tree, so a mark in one is a mark of the text; a footnote that names itself loses no word and is not told.

use crate::markdown::{self, footnote_nest, footnote_unused};

/// How many footnotes of one kind are named; the others are one count.
const NAMED: usize = 5;

/// The line (1 based) of the note as stored of the definition `i` of `defs`, the definitions of the gated text: the same place among the definitions of its label in `ours`,
/// those of the stored text. None when the two texts do not have the same number of definitions of that label.
pub(super) fn line_of(ours: &[markdown::FootnoteDef], defs: &[markdown::FootnoteDef], i: usize) -> Option<usize> {
    let label = &defs[i].label;
    let nth = defs[..i].iter().filter(|d| d.label == *label).count();
    let total = defs.iter().filter(|d| d.label == *label).count();
    let theirs: Vec<&markdown::FootnoteDef> = ours.iter().filter(|d| d.label == *label).collect();
    (theirs.len() == total).then(|| theirs[nth].lines.start + 1)
}

/// The names of the first [`NAMED`] words, and `more(n)` as the last for the `n` that are left.
fn bounded(mut named: Vec<String>, more: impl Fn(usize) -> String) -> Vec<String> {
    if named.len() > NAMED {
        let rest = named.len() - NAMED;
        named.truncate(NAMED);
        named.push(more(rest));
    }
    named
}

/// The warnings of the footnotes of a note: `original` is the stored text, `gated` what the gate left of it (the text the tree is made of). Never a word of a footnote.
pub fn warnings(original: &str, gated: &str) -> Vec<String> {
    if !gated.contains("]:") {
        return Vec::new();
    }
    let notes = markdown::find_footnotes(gated);
    if notes.defs.is_empty() {
        return Vec::new();
    }
    let unused = footnote_unused::unused(gated);
    let lines = markdown::lines_with_offsets(gated);
    // (the index of a definition that nobody uses) and (the index of a used definition, the label of a footnote that its text has a mark of)
    let mut gone: Vec<usize> = Vec::new();
    let mut inside: Vec<(usize, String)> = Vec::new();
    for (i, d) in notes.defs.iter().enumerate() {
        if unused.iter().any(|u| u.line == d.lines.start) {
            gone.push(i);
            continue;
        }
        let mut seen: Vec<String> = Vec::new();
        for l in d.lines.clone() {
            let Some(&(_, line)) = lines.get(l) else { continue };
            for (_, label) in footnote_nest::marks_in_line(line) {
                // (a footnote that names itself loses no word; a label without a definition is no footnote in the tree)
                if label != d.label && notes.def(&label).is_some() && !seen.contains(&label) {
                    seen.push(label.clone());
                    inside.push((i, label));
                }
            }
        }
    }
    if gone.is_empty() && inside.is_empty() {
        return Vec::new();
    }
    let ours = markdown::find_footnotes(&super::stripped::comment_free_lines(original)).defs;
    let at = |i: usize| line_of(&ours, &notes.defs, i).map(|l| format!(" (line {l})")).unwrap_or_default();
    let mut out = bounded(gone.iter().map(|&i| format!("footnote “{}”{} is not used and is not sent", notes.defs[i].label, at(i))).collect(), |n| format!("{n} more footnotes are not used and are not sent"));
    out.extend(bounded(inside.iter().map(|(i, inner)| format!("footnote “{inner}” is used inside footnote “{}”{}: the page may not show it there", notes.defs[*i].label, at(*i))).collect(), |n| {
        format!("{n} more footnotes are used inside other footnotes: the page may not show them there")
    }));
    out
}
