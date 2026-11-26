//! The match engine of the find bar and of Vim's `/` (EDIT-133, EDIT-134): pure functions over
//! text, no UI.
//!
//! Every search runs through the `regex` crate (linear time): a literal needle is escaped first,
//! so the options behave alike in both modes. Positions are **byte** offsets into the text; a
//! caller with a character cursor converts.

use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// Matches after which `find_all` stops and says it was cut.
pub const MAX_MATCHES: usize = 10_000;
/// The largest compiled pattern; a bigger one is an error, so no input stalls the app.
const SIZE_LIMIT: usize = 10 * 1024 * 1024;

/// What to look for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub needle: String,
    /// Off: compared ignoring case by Unicode case folding.
    pub match_case: bool,
    /// A match must not touch a letter, digit or `_` on either side.
    pub whole_word: bool,
    /// The needle is a pattern, not text.
    pub regex: bool,
    /// Only matches inside this byte range (EDIT-137).
    pub within: Option<Range<usize>>,
}

impl Query {
    /// A literal needle that ignores case, with no other option (Vim's search, EDIT-134).
    pub fn literal(needle: &str) -> Query {
        Query { needle: needle.to_string(), ..Query::default() }
    }
}

/// An invalid or too big pattern: one line of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindError(pub String);

impl std::fmt::Display for FindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The matches of a search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Byte ranges in text order, never overlapping.
    pub matches: Vec<Range<usize>>,
    /// There were more than `MAX_MATCHES`; the rest is not listed.
    pub cut: bool,
}

/// The last line of an error text of the crate (its first lines echo the pattern).
fn one_line(e: &regex::Error) -> FindError {
    let text = e.to_string();
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("invalid pattern");
    FindError(line.strip_prefix("error: ").unwrap_or(line).to_string())
}

fn compile(query: &Query) -> Result<Regex, FindError> {
    let pattern = if query.regex { query.needle.clone() } else { regex::escape(&query.needle) };
    RegexBuilder::new(&pattern).case_insensitive(!query.match_case).multi_line(true).crlf(true).size_limit(SIZE_LIMIT).build().map_err(|e| one_line(&e))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The part of the text that is searched, and where it starts in the whole text.
fn scope<'a>(text: &'a str, query: &Query) -> (&'a str, usize) {
    match &query.within {
        Some(r) => {
            let end = r.end.min(text.len());
            let start = r.start.min(end);
            if text.is_char_boundary(start) && text.is_char_boundary(end) {
                (&text[start..end], start)
            } else {
                ("", 0)
            }
        }
        None => (text, 0),
    }
}

/// All matches of `query` in `text`.
pub fn find_all(text: &str, query: &Query) -> Result<Found, FindError> {
    let mut found = Found::default();
    if query.needle.is_empty() {
        return Ok(found);
    }
    let re = compile(query)?;
    let (hay, base) = scope(text, query);
    let mut at = 0;
    while at <= hay.len() {
        let Some(m) = re.find_at(hay, at) else { break };
        let (s, e) = (base + m.start(), base + m.end());
        let step = hay[m.start()..].chars().next().map_or(1, char::len_utf8);
        if m.is_empty() {
            at = m.start() + step;
            continue;
        }
        if query.whole_word {
            let before = text[..s].chars().next_back().is_some_and(is_word);
            let after = text[e..].chars().next().is_some_and(is_word);
            if before || after {
                at = m.start() + step;
                continue;
            }
        }
        if found.matches.len() == MAX_MATCHES {
            found.cut = true;
            break;
        }
        found.matches.push(s..e);
        at = m.end();
    }
    Ok(found)
}

/// The index of the first match starting at or after `from` (forward) or the last one starting
/// before it (backward), wrapping around the ends; `None` without matches.
pub fn next_match(matches: &[Range<usize>], from: usize, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    if forward {
        Some(matches.iter().position(|m| m.start >= from).unwrap_or(0))
    } else {
        Some(matches.iter().rposition(|m| m.start < from).unwrap_or(matches.len() - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(needle: &str) -> Query {
        Query::literal(needle)
    }

    fn ranges(text: &str, query: &Query) -> Vec<Range<usize>> {
        find_all(text, query).unwrap().matches
    }

    fn rx(needle: &str) -> Query {
        Query { regex: true, ..q(needle) }
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_a_literal_needle_ignores_case_unless_match_case_is_on() {
        assert_eq!(ranges("Apple apple APPLE", &q("apple")), vec![0..5, 6..11, 12..17]);
        let strict = Query { match_case: true, ..q("apple") };
        assert_eq!(ranges("Apple apple APPLE", &strict), vec![6..11]);
        assert_eq!(ranges("Die STRAẞE", &q("straße")).len(), 1);
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_whole_word_needs_no_letter_digit_or_underscore_next_to_the_match() {
        let w = Query { whole_word: true, ..q("cat") };
        assert_eq!(ranges("cat concat cat_ 3cat cat.", &w), vec![0..3, 21..24]);
        assert_eq!(ranges("äcat cat", &w), vec![6..9]);
        let wr = Query { whole_word: true, regex: true, ..q("c.t") };
        assert_eq!(ranges("cut scut cot", &wr), vec![0..3, 9..12]);
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_a_literal_needle_is_no_pattern() {
        assert_eq!(ranges("a.b axb a*b", &q("a.b")), vec![0..3]);
        assert_eq!(ranges("a.b axb a*b", &q("a*b")), vec![8..11]);
        assert!(find_all("x", &q("(")).is_ok());
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_regex_matches_per_line_and_skips_empty_matches() {
        assert_eq!(ranges("ab\ncd", &rx("^.")), vec![0..1, 3..4]);
        assert_eq!(ranges("ab\ncd", &rx(".$")), vec![1..2, 4..5]);
        assert_eq!(ranges("ab\ncd", &rx("b.c")), Vec::<Range<usize>>::new());
        assert_eq!(ranges("ab\ncd", &rx(r"b\nc")), vec![1..4]);
        assert_eq!(ranges("aXb", &rx("x*")), vec![1..2]);
        assert_eq!(ranges("a1 b22", &rx("(?i)[A-Z]\\d+")), vec![0..2, 3..6]);
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_an_invalid_or_too_big_pattern_is_an_error_with_one_line() {
        let e = find_all("ab", &rx("(ab")).unwrap_err();
        assert!(!e.0.contains('\n') && !e.0.is_empty(), "{e:?}");
        assert!(e.0.contains("unclosed group"), "{e:?}");
        let e = find_all("ab", &rx(r"\pL{100}{100}{100}")).unwrap_err();
        assert!(!e.0.contains('\n') && !e.0.is_empty(), "{e:?}");
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_matches_are_in_order_non_overlapping_and_on_character_boundaries() {
        assert_eq!(ranges("aaaa", &q("aa")), vec![0..2, 2..4]);
        let text = "äöü äöü";
        for r in ranges(text, &q("ö")) {
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        }
        assert!(ranges(text, &rx("")).is_empty(), "an empty needle has no matches");
        let m = ranges(text, &rx("."));
        assert!(m.windows(2).all(|w| w[0].end <= w[1].start));
        assert_eq!(m.len(), text.chars().count());
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_next_match_wraps_around_in_both_directions() {
        let m = vec![2..3, 6..7, 10..11];
        assert_eq!(next_match(&m, 0, true), Some(0));
        assert_eq!(next_match(&m, 2, true), Some(0), "a match starting at from counts");
        assert_eq!(next_match(&m, 3, true), Some(1));
        assert_eq!(next_match(&m, 11, true), Some(0), "wraps after the last");
        assert_eq!(next_match(&m, 10, false), Some(1));
        assert_eq!(next_match(&m, 2, false), Some(2), "wraps before the first");
        assert_eq!(next_match(&[], 0, true), None);
        assert_eq!(next_match(&[], 0, false), None);
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_the_within_range_limits_the_matches() {
        let text = "a a a a";
        let within = Query { within: Some(2..5), ..q("a") };
        assert_eq!(ranges(text, &within), vec![2..3, 4..5]);
        let anchored = Query { within: Some(2..5), ..rx("^a") };
        assert_eq!(ranges(text, &anchored), vec![2..3], "the range is its own text");
        let out = Query { within: Some(40..50), ..q("a") };
        assert!(ranges(text, &out).is_empty());
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_crlf_text_and_multibyte_text_keep_their_boundaries() {
        let text = "ab\r\ncd\r\n";
        assert_eq!(ranges(text, &rx("b$")), vec![1..2]);
        assert_eq!(ranges(text, &rx("^c")), vec![4..5]);
        assert_eq!(ranges(text, &rx("b.")), Vec::<Range<usize>>::new());
        assert_eq!(ranges("日本語 日本", &q("日本")), vec![0..6, 10..16]);
    }

    // spec: EDIT-133
    #[test]
    fn edit_133_more_than_ten_thousand_matches_are_cut_and_say_so() {
        let f = find_all(&"a".repeat(MAX_MATCHES + 5), &q("a")).unwrap();
        assert_eq!((f.matches.len(), f.cut), (MAX_MATCHES, true));
        let f = find_all(&"a".repeat(MAX_MATCHES), &q("a")).unwrap();
        assert_eq!((f.matches.len(), f.cut), (MAX_MATCHES, false));
    }
}
