//! The callouts of a note: where each starts and ends, its type, fold mark, title and body, with
//! nesting (EDIT-158). Pure, no UI.

use super::{parse_head, Fold, Kind};
use crate::markdown;
use crate::thesis::Lang;
use std::ops::Range;

/// A callout of a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Callout {
    /// 0 for a callout of the note, 1 for one in the body of that, and so on
    pub depth: usize,
    /// the line numbers (from 0) of the whole callout, the `[!type]` line first
    pub lines: Range<usize>,
    /// the lines of the body: after the `[!type]` line, to the end; empty for a title alone
    pub body: Range<usize>,
    /// the type; an unknown word is `Note`
    pub kind: Kind,
    /// the type word as written, in lower case (`tldr`, `my-type`)
    pub word: String,
    pub fold: Option<Fold>,
    /// the title as written; `None` for none
    pub title: Option<String>,
}

impl Callout {
    /// The title to show: the one written, else the name of the type in `lang`.
    pub fn shown_title(&self, lang: Lang) -> String {
        self.title.clone().unwrap_or_else(|| self.kind.label(lang).to_string())
    }

    /// Whether it can be folded: it has a fold mark.
    pub fn foldable(&self) -> bool {
        self.fold.is_some()
    }

    /// Whether the body is hidden when the note is opened: the mark is `-`.
    pub fn starts_folded(&self) -> bool {
        self.fold == Some(Fold::Closed)
    }
}

impl Kind {
    /// The 13 built-in types, in the order of the specification.
    pub const BUILTIN: [Kind; 13] = [Kind::Note, Kind::Abstract, Kind::Info, Kind::Todo, Kind::Tip, Kind::Success, Kind::Question, Kind::Warning, Kind::Failure, Kind::Danger, Kind::Bug, Kind::Example, Kind::Quote];

    /// The name of the type as a title, in the language of the note.
    pub const fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Kind::Note, Lang::De) => "Hinweis",
            (Kind::Note, Lang::En) => "Note",
            (Kind::Abstract, Lang::De) => "Zusammenfassung",
            (Kind::Abstract, Lang::En) => "Abstract",
            (Kind::Info, _) => "Info",
            (Kind::Todo, Lang::De) => "Aufgabe",
            (Kind::Todo, Lang::En) => "Todo",
            (Kind::Tip, Lang::De) => "Tipp",
            (Kind::Tip, Lang::En) => "Tip",
            (Kind::Success, Lang::De) => "Erfolg",
            (Kind::Success, Lang::En) => "Success",
            (Kind::Question, Lang::De) => "Frage",
            (Kind::Question, Lang::En) => "Question",
            (Kind::Warning, Lang::De) => "Warnung",
            (Kind::Warning, Lang::En) => "Warning",
            (Kind::Failure, Lang::De) => "Fehlschlag",
            (Kind::Failure, Lang::En) => "Failure",
            (Kind::Danger, Lang::De) => "Gefahr",
            (Kind::Danger, Lang::En) => "Danger",
            (Kind::Bug, Lang::De) => "Fehler",
            (Kind::Bug, Lang::En) => "Bug",
            (Kind::Example, Lang::De) => "Beispiel",
            (Kind::Example, Lang::En) => "Example",
            (Kind::Quote, Lang::De) => "Zitat",
            (Kind::Quote, Lang::En) => "Quote",
            (Kind::Carousel, Lang::De) => "Karussell",
            (Kind::Carousel, Lang::En) => "Carousel",
        }
    }
}

/// The number of `>` marks a line starts with (blanks between them are fine) and the text after them.
fn levels(line: &str) -> (usize, &str) {
    let mut rest = line.trim_start();
    let mut n = 0;
    while let Some(r) = rest.strip_prefix('>') {
        n += 1;
        rest = r.trim_start();
    }
    (n, rest)
}

/// The text of `line` after exactly `n` quote marks, for a line that has at least `n`.
fn after(line: &str, n: usize) -> &str {
    let mut rest = line.trim_start();
    for _ in 0..n {
        rest = rest.strip_prefix('>').unwrap_or(rest).trim_start();
    }
    rest
}

/// The lines in a fenced code block, also one inside a quote (`> ```), which `fenced_code_lines`
/// does not see.
fn fenced_lines(text: &str, lines: &[(usize, &str)]) -> Vec<bool> {
    let mut out = markdown::fenced_code_lines(text);
    let mut quoted = false;
    for (flag, (_, line)) in out.iter_mut().zip(lines) {
        let (n, rest) = levels(line);
        if n == 0 {
            quoted = false;
        } else if rest.starts_with("```") || rest.starts_with("~~~") {
            quoted = !quoted;
            *flag = true;
        } else {
            *flag |= quoted;
        }
    }
    out
}

/// The callouts of `text`, outer before inner, in the order they start.
pub fn find(text: &str) -> Vec<Callout> {
    if !text.contains("[!") {
        return Vec::new();
    }
    let lines = markdown::lines_with_offsets(text);
    let fenced = fenced_lines(text, &lines);
    let marks: Vec<usize> = lines.iter().map(|l| levels(l.1).0).collect();
    let mut out = Vec::new();
    scan(&lines.iter().map(|l| l.1).collect::<Vec<_>>(), &fenced, &marks, markdown::front_matter_lines(text)..lines.len(), 0, &mut out);
    out
}

/// The callouts of depth `depth` in the lines `range`, each with the ones inside it.
fn scan(lines: &[&str], fenced: &[bool], marks: &[usize], range: Range<usize>, depth: usize, out: &mut Vec<Callout>) {
    let mut i = range.start;
    while i < range.end {
        // a head starts its quote block: the line before does not have this level
        let starts = i == 0 || marks[i - 1] <= depth;
        let head = if fenced[i] || marks[i] <= depth || !starts { None } else { parse_head(after(lines[i], depth + 1)) };
        let Some((kind, fold, title)) = head else {
            i += 1;
            continue;
        };
        let mut end = i + 1;
        while end < range.end && marks[end] > depth {
            end += 1;
        }
        let word = after(lines[i], depth + 1).trim_start_matches("[!").split(']').next().unwrap_or("").to_lowercase();
        out.push(Callout { depth, lines: i..end, body: i + 1..end, kind, word, fold, title: Some(title.to_string()).filter(|t| !t.is_empty()) });
        scan(lines, fenced, marks, i + 1..end, depth + 1, out);
        i = end;
    }
}
