//! The structure buttons of the formula builder and the placeholders they leave (EDIT-147,
//! EDIT-148): a snippet of TeX with a `□` at each place to fill, and the editing of the TeX field
//! around them. All positions here are **chars** of the field's text, as egui's cursor counts them.

use crate::math::parse::PLACEHOLDER;
use std::ops::Range;

/// A structure button: what it is called, and its TeX with a placeholder at each place to fill.
#[derive(Clone, Copy, Debug)]
pub struct Structure {
    pub name: &'static str,
    pub snippet: &'static str,
    /// What the button's picture shows: the structure with something in its places, so that buttons that differ only in
    /// a command (`\mathbb`, `\mathbf`, `\hat`, `\bar`) look different. Clicking inserts `snippet`, not this.
    pub sample: &'static str,
}

/// The structures (EDIT-147), in the order of the buttons.
pub const STRUCTURES: &[Structure] = &[
    Structure { name: "Fraction", snippet: "\\frac{□}{□}", sample: "\\frac{a}{b}" },
    Structure { name: "Square root", snippet: "\\sqrt{□}", sample: "\\sqrt{x}" },
    Structure { name: "Root with index", snippet: "\\sqrt[□]{□}", sample: "\\sqrt[3]{x}" },
    Structure { name: "Subscript", snippet: "□_{□}", sample: "x_{i}" },
    Structure { name: "Superscript", snippet: "□^{□}", sample: "x^{2}" },
    Structure { name: "Sum", snippet: "\\sum_{□}^{□} □", sample: "\\sum_{i=1}^{n} a_i" },
    Structure { name: "Integral", snippet: "\\int_{□}^{□} □\\,d□", sample: "\\int_{0}^{1} f\\,dx" },
    Structure { name: "Limit", snippet: "\\lim_{□ \\to □} □", sample: "\\lim_{x \\to 0} f" },
    Structure { name: "Round brackets", snippet: "\\left(□\\right)", sample: "\\left(x\\right)" },
    Structure { name: "Square brackets", snippet: "\\left[□\\right]", sample: "\\left[x\\right]" },
    Structure { name: "Curly brackets", snippet: "\\left\\{□\\right\\}", sample: "\\left\\{x\\right\\}" },
    Structure { name: "Bars", snippet: "\\left|□\\right|", sample: "\\left|x\\right|" },
    Structure { name: "Matrix", snippet: "\\begin{matrix} □ & □ \\\\ □ & □ \\end{matrix}", sample: "\\begin{matrix} a & b \\\\ c & d \\end{matrix}" },
    Structure { name: "Matrix with round brackets", snippet: "\\begin{pmatrix} □ & □ \\\\ □ & □ \\end{pmatrix}", sample: "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}" },
    Structure { name: "Matrix with square brackets", snippet: "\\begin{bmatrix} □ & □ \\\\ □ & □ \\end{bmatrix}", sample: "\\begin{bmatrix} a & b \\\\ c & d \\end{bmatrix}" },
    Structure { name: "Cases", snippet: "\\begin{cases} □ & □ \\\\ □ & □ \\end{cases}", sample: "\\begin{cases} a & b \\\\ c & d \\end{cases}" },
    Structure { name: "Hat", snippet: "\\hat{□}", sample: "\\hat{x}" },
    Structure { name: "Bar", snippet: "\\bar{□}", sample: "\\bar{x}" },
    Structure { name: "Vector", snippet: "\\vec{□}", sample: "\\vec{v}" },
    Structure { name: "Dot", snippet: "\\dot{□}", sample: "\\dot{x}" },
    Structure { name: "Tilde", snippet: "\\tilde{□}", sample: "\\tilde{x}" },
    Structure { name: "Overline", snippet: "\\overline{□}", sample: "\\overline{AB}" },
    Structure { name: "Text", snippet: "\\text{□}", sample: "\\text{abc}" },
    Structure { name: "Blackboard bold", snippet: "\\mathbb{□}", sample: "\\mathbb{R}" },
    Structure { name: "Bold", snippet: "\\mathbf{□}", sample: "\\mathbf{x}" },
    Structure { name: "Script", snippet: "\\mathcal{□}", sample: "\\mathcal{L}" },
];

/// The byte of char index `at` in `text` (the end when it is past it).
fn byte_of(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(b, _)| b)
}

/// The chars of `text` that are placeholders, as char indexes.
pub fn placeholders(text: &str) -> Vec<usize> {
    text.chars().enumerate().filter(|(_, c)| *c == PLACEHOLDER).map(|(i, _)| i).collect()
}

/// The placeholder Tab (`forward`) or Shift+Tab goes to from the selection `sel`: the first one at or after its end, or
/// the last one that ends at or before its start. `None` when there is none in that direction. The result is the
/// placeholder's one char, to be selected.
pub fn next_placeholder(text: &str, sel: Range<usize>, forward: bool) -> Option<Range<usize>> {
    let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let all = placeholders(text);
    let found = if forward { all.into_iter().find(|&i| i >= end) } else { all.into_iter().rev().find(|&i| i < start) };
    found.map(|i| i..i + 1)
}

/// What an insert did to the field: the new text and the selection to set (chars).
#[derive(Debug, PartialEq, Eq)]
pub struct Inserted {
    pub text: String,
    pub select: Range<usize>,
}

/// Put `snippet` into `text` in place of the selection `sel` (chars). A selection is put into the first placeholder of
/// the snippet (the snippet's first placeholder is replaced by it); then the first placeholder that is left is selected,
/// or, when none is left, the cursor is put behind the snippet. A snippet that ends in a letter (a command such as
/// `\alpha`) gets a space after it when the text goes on without one, so that the next letter is not part of its name.
pub fn insert_snippet(text: &str, sel: Range<usize>, snippet: &str) -> Inserted {
    let (a, b) = (sel.start.min(sel.end).min(text.chars().count()), sel.start.max(sel.end).min(text.chars().count()));
    let (ba, bb) = (byte_of(text, a), byte_of(text, b));
    let chosen = &text[ba..bb];
    let mut piece = snippet.to_string();
    if !chosen.is_empty() {
        if let Some(at) = piece.find(PLACEHOLDER) {
            piece.replace_range(at..at + PLACEHOLDER.len_utf8(), chosen);
        }
    }
    let after = text[bb..].chars().next();
    if piece.chars().last().is_some_and(|c| c.is_ascii_alphabetic()) && after.is_some_and(|c| !c.is_whitespace()) {
        piece.push(' ');
    }
    let mut out = String::with_capacity(text.len() + piece.len());
    out.push_str(&text[..ba]);
    out.push_str(&piece);
    out.push_str(&text[bb..]);
    let first = out[ba..].chars().position(|c| c == PLACEHOLDER).filter(|&i| i < piece.chars().count());
    let select = match first {
        Some(i) => a + i..a + i + 1,
        None => {
            let end = a + piece.chars().count();
            end..end
        }
    };
    Inserted { text: out, select }
}
