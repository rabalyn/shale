//! The markers of a group block (PPL-043): plain Markdown with a word and the date of the change. A person's line is found by
//! the person's link whatever the marker, colour or language, so a line keeps only its latest state. [`around`] finds the marker Shale wrote
//! itself around a link (only in the words it writes, never a person's own), so that an update replaces that and the link, never the text a person wrote on the line (#1466).

use std::ops::Range;

/// What happened to a person in a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Removed,
    Added,
    Changed,
}

/// The background of an added person (green).
pub const GREEN: &str = "#c6efce";
/// The background of a changed person (yellow).
pub const YELLOW: &str = "#ffeb9c";

/// The three words of the markers, in the language of the window (they are messages of `i18n/`; a thread without the window's language
/// gets them from here, so the words are taken on the window's thread and handed over).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub removed: String,
    pub added: String,
    pub changed: String,
}

impl Words {
    /// The words in this thread's language.
    pub fn current() -> Words {
        Words { removed: crate::i18n::tr("group-marker-removed"), added: crate::i18n::tr("group-marker-added"), changed: crate::i18n::tr("group-marker-changed") }
    }

    fn of(&self, mark: Mark) -> &str {
        match mark {
            Mark::Removed => &self.removed,
            Mark::Added => &self.added,
            Mark::Changed => &self.changed,
        }
    }
}

/// What follows `> - ` for a person marked `mark` on `date` (`2026-12-14`): `link` is the person's link as the line has it.
pub fn content(mark: Mark, link: &str, date: &str, words: &Words) -> String {
    let word = words.of(mark);
    match mark {
        Mark::Removed => format!("{STRIKE}{link}{STRIKE} ({word} {date})"),
        Mark::Added => format!("{}{link} ({word} {date}){CLOSE}", open(GREEN)),
        Mark::Changed => format!("{}{link} ({word} {date}){CLOSE}", open(YELLOW)),
    }
}

const STRIKE: &str = "~~";
const CLOSE: &str = "</mark>";

/// The opening tag of a coloured marker.
fn open(colour: &str) -> String {
    format!("<mark style=\"background: {colour};\">")
}

/// What lies around a link of a block line (#1466).
#[derive(Debug, PartialEq, Eq)]
pub enum Around {
    /// the link has no `~~` and no `<mark` around it: only the link is replaced
    Plain,
    /// the exact marker Shale writes (with a word it writes for that form, in any language of `i18n/`) (`~~LINK~~ (WORD DATE)`, or `<mark style="background: #c6efce;">LINK … (WORD DATE)</mark>`, also
    /// with #ffeb9c): `range` is all of it and `kept` the text a person typed inside a `<mark` between the link and ` (WORD DATE)`
    /// `mark` and `date` are what the marker says (PPL-052)
    Marker { range: Range<usize>, kept: String, mark: Mark, date: String },
    /// the link is wrapped in `~~` or lies in a `<mark …>` that is not Shale's exact form (a person's own, or an edited one): nothing is replaced
    Foreign,
}

/// The words Shale has written in each language of `i18n/` (the `group-marker-*` messages), so that its own marker is recognised
/// whatever the window's language was when it wrote it. A thread has not the window's language, so they are listed here;
/// `ppl_043_the_known_words_hold_every_word_of_every_language_file` compares the lists with `i18n/`. **A reworded message must keep
/// its old word in the list** (an older note still holds it) and add the new one, or Shale takes its own old marker for a person's.
const REMOVED_WORDS: &[&str] = &["removed", "entfernt"];
const ADDED_WORDS: &[&str] = &["added", "hinzugefügt"];
const CHANGED_WORDS: &[&str] = &["changed", "geändert"];

/// Is `word` one Shale writes for `mark`: a word of the language files, or of the `words` in use?
fn is_word_of(mark: Mark, word: &str, words: &Words) -> bool {
    let known = match mark {
        Mark::Removed => REMOVED_WORDS,
        Mark::Added => ADDED_WORDS,
        Mark::Changed => CHANGED_WORDS,
    };
    known.contains(&word) || words.of(mark) == word
}

/// Is `s` (the inside of the brackets) `WORD DATE`: a word Shale writes for `mark` ([`is_word_of`]), then `YYYY-MM-DD`?
fn word_date(s: &str, mark: Mark, words: &Words) -> bool {
    let Some((word, date)) = s.rsplit_once(' ') else { return false };
    let d = date.as_bytes();
    let date_ok = d.len() == 10 && d.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    date_ok && is_word_of(mark, word, words)
}

/// The day of `WORD DATE`, checked by [`word_date`] before.
fn date_of(s: &str) -> String {
    s.rsplit_once(' ').map_or("", |(_, d)| d).to_string()
}

/// The byte where ` (WORD DATE)` starts when `s` ends with it.
fn stamp_start(s: &str, mark: Mark, words: &Words) -> Option<usize> {
    let inner = s.strip_suffix(')')?;
    let open_at = inner.rfind('(')?;
    let at = open_at.checked_sub(1).filter(|a| s.as_bytes()[*a] == b' ')?;
    word_date(&inner[open_at + 1..], mark, words).then_some(at)
}

/// The byte where the word and date start in `inner`, the text of a `<mark>` of the colour `rgba`, when it is a marker that Shale wrote
/// for an added or a changed person (EDIT-479): the colour alone makes no marker.
pub fn own_stamp(inner: &str, rgba: [u8; 4], words: &Words) -> Option<usize> {
    let mark = [(GREEN, Mark::Added), (YELLOW, Mark::Changed)].into_iter().find(|(colour, _)| crate::colour_tags::parse_hex(colour) == Some(rgba))?.1;
    stamp_start(inner, mark, words)
}

/// What lies around the link `link` (a byte range of `line`) of a block line: Shale's own marker (with what a person typed in it), nothing,
/// or something Shale cannot tell from the person's own text. Never guesses: only the exact form is a [`Around::Marker`], and its word
/// must be one Shale writes for that form: "removed" for `~~`, "added" for the green and "changed" for the yellow `<mark>`.
pub fn around(line: &str, link: Range<usize>, words: &Words) -> Around {
    let (Some(before), Some(after)) = (line.get(..link.start), line.get(link.end..)) else { return Around::Foreign };
    for (colour, mark) in [(GREEN, Mark::Added), (YELLOW, Mark::Changed)] {
        let tag = open(colour);
        let (Some(head), Some(end)) = (before.strip_suffix(tag.as_str()), after.find(CLOSE)) else { continue };
        if let Some(typed) = stamp_start(&after[..end], mark, words) {
            let kept = &after[..typed];
            // the first `</mark>` is then the end of a mark of the person's own inside this one
            if kept.contains("<mark") || kept.contains("</mark") {
                return Around::Foreign;
            }
            let date = date_of(after[typed..end].trim_end_matches(')'));
            return Around::Marker { range: head.len()..link.end + end + CLOSE.len(), kept: kept.to_string(), mark, date };
        }
    }
    if let (Some(head), Some(rest)) = (before.strip_suffix(STRIKE), after.strip_prefix(STRIKE)) {
        if let Some(inner) = rest.strip_prefix(" (").and_then(|r| r.split_once(')')).map(|(i, _)| i).filter(|i| word_date(i, Mark::Removed, words)) {
            return Around::Marker { range: head.len()..link.end + STRIKE.len() + 2 + inner.len() + 1, kept: String::new(), mark: Mark::Removed, date: date_of(inner) };
        }
    }
    let in_mark = before.rfind("<mark") > before.rfind(CLOSE);
    if in_mark || before.ends_with(STRIKE) || after.starts_with(STRIKE) {
        Around::Foreign
    } else {
        Around::Plain
    }
}

#[cfg(test)]
mod stamp_tests {
    use super::*;

    // spec: EDIT-479
    #[test]
    fn edit_479_only_a_marker_in_shales_form_and_colour_has_a_stamp() {
        let words = Words::current();
        let rgba = |c: &str| crate::colour_tags::parse_hex(c).unwrap();
        let inner = format!("[[Anna]] ({} 2026-12-21)", words.of(Mark::Added));
        assert_eq!(own_stamp(&inner, rgba(GREEN), &words), Some("[[Anna]]".len()));
        assert_eq!(own_stamp(&inner, rgba(YELLOW), &words), None, "the word of the other colour");
        assert_eq!(own_stamp(&inner, rgba("#000080"), &words), None, "a colour of the person's own");
        assert_eq!(own_stamp("[[Anna]] (hello)", rgba(GREEN), &words), None);
    }
}
