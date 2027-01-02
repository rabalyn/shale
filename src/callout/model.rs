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
    /// The type it is drawn as: a `[!carousel]` that holds no image line is a note (EDIT-158).
    pub fn drawn_kind(&self) -> Kind {
        if self.kind == Kind::Carousel {
            Kind::Note
        } else {
            self.kind
        }
    }

    /// The title to show: the one written, else the name of the type in `lang`; an attendee list written with a word of the vault's
    /// own is named by that word (EDIT-472).
    pub fn shown_title(&self, lang: Lang) -> String {
        let own = self.kind == Kind::Attendees && self.word != super::attendees::WORD;
        self.title.clone().unwrap_or_else(|| if own { super::custom::title(&self.word) } else { self.drawn_kind().name(lang) })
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
    /// The 13 built-in types, in the order of the specification (the LaTeX export defines a box for each, TEX-068).
    pub const BUILTIN: [Kind; 13] = [Kind::Note, Kind::Abstract, Kind::Info, Kind::Todo, Kind::Tip, Kind::Success, Kind::Question, Kind::Warning, Kind::Failure, Kind::Danger, Kind::Bug, Kind::Example, Kind::Quote];

    /// The name in the language of the interface.
    pub fn ui_label(self) -> &'static str {
        self.label(if crate::i18n::language_tag().starts_with("de") { Lang::De } else { Lang::En })
    }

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
            (Kind::Attendees, Lang::De) => "Teilnehmer",
            (Kind::Attendees, Lang::En) => "Attendees",
            (Kind::Group, Lang::De) => "Gruppe",
            (Kind::Group, Lang::En) => "Group",
            // a custom type has the name it is given (`name`)
            (Kind::Custom(_), _) => "",
        }
    }

    /// The title of a callout of this type that has none (EDIT-158, EDIT-162): the name of a
    /// built-in type in the language of the note, a custom type's name with a capital letter.
    pub fn name(self, lang: Lang) -> String {
        match self {
            Kind::Custom(i) => super::custom::get(i, |r| super::custom::title(&r.name)).unwrap_or_else(|| Kind::Note.label(lang).to_string()),
            k => k.label(lang).to_string(),
        }
    }

    /// The built-in type whose shape and colour family this one is drawn with: itself, and for a
    /// custom type the icon it chose (`note` when the list changed since the note was read).
    pub fn shape(self) -> Kind {
        match self {
            Kind::Custom(i) => super::custom::get(i, |r| r.icon).unwrap_or(Kind::Note),
            Kind::Group => Kind::Attendees,
            k => k,
        }
    }
}

/// The number of `>` marks a line starts with (blanks between them are fine) and the text after them.
pub(super) fn levels(line: &str) -> (usize, &str) {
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
pub(super) fn fenced_lines(text: &str, lines: &[(usize, &str)]) -> Vec<bool> {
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

/// The place of the fold mark in the head line `line` of a callout: the byte after the `]` of
/// the marker, when it is `-` or `+`.
pub fn mark_in_line(line: &str) -> Option<usize> {
    let open = line.find("[!")?;
    let at = open + line[open..].find(']')? + 1;
    matches!(line.as_bytes().get(at), Some(b'-' | b'+')).then_some(at)
}

/// Write the fold mark `to` at byte `offset` of `text`, where the other mark stands: one character,
/// nothing else (EDIT-159). False when there is no other mark there, or the place is not that of the mark of a callout's head line
/// (nothing changes).
pub fn set_mark(text: &mut String, offset: usize, to: Fold) -> bool {
    let (from, to) = match to {
        Fold::Open => (b'-', "+"),
        Fold::Closed => (b'+', "-"),
    };
    if text.as_bytes().get(offset) != Some(&from) {
        return false;
    }
    let start = text[..offset].rfind('\n').map_or(0, |n| n + 1);
    let head = text[start..].split('\n').next().unwrap_or_default();
    if !head.trim_start().starts_with('>') || mark_in_line(head) != Some(offset - start) {
        return false;
    }
    text.replace_range(offset..offset + 1, to);
    true
}

/// The body of a callout as a text of its own: the quote marks of the callout taken off every
/// line (the marks and one blank each), so that it reads as the note text it is (EDIT-159).
#[derive(Debug, PartialEq)]
pub struct Body {
    pub text: String,
    /// per line of `text`: where it starts there, and where its content starts in the note
    lines: Vec<(usize, usize)>,
}

impl Body {
    /// The byte of the note that the byte `offset` of the body text is.
    pub fn original(&self, offset: usize) -> usize {
        let k = self.lines.partition_point(|(own, _)| *own <= offset).saturating_sub(1);
        self.lines.get(k).map_or(offset, |(own, note)| note + offset - own)
    }
}

/// How many bytes the `n` quote marks (with the blanks before them and one after each) take off the start of `line`.
pub(super) fn marks_len(line: &str, n: usize) -> usize {
    let mut at = 0;
    for _ in 0..n {
        let rest = &line[at..];
        let blanks = rest.len() - rest.trim_start().len();
        if !rest[blanks..].starts_with('>') {
            break;
        }
        at += blanks + 1;
        if line[at..].starts_with(' ') {
            at += 1;
        }
    }
    at
}

/// The body of `c` in `text`.
pub fn body(text: &str, c: &Callout) -> Body {
    let all = markdown::lines_with_offsets(text);
    let mut out = Body { text: String::new(), lines: Vec::new() };
    for (start, line) in all.get(c.body.clone()).unwrap_or_default() {
        let cut = marks_len(line, c.depth + 1);
        out.lines.push((out.text.len(), start + cut));
        out.text.push_str(&line[cut..]);
        out.text.push('\n');
    }
    out
}
