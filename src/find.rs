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
    // the check line of a note is never selected (OWN-021)
    let check = crate::own::output::check_ranges(text);
    let mut at = 0;
    while at <= hay.len() {
        let Some(m) = re.find_at(hay, at) else { break };
        let (s, e) = (base + m.start(), base + m.end());
        let step = hay[m.start()..].chars().next().map_or(1, char::len_utf8);
        if m.is_empty() {
            at = m.start() + step;
            continue;
        }
        if check.iter().any(|r| r.start < e && s < r.end) {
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

/// The text a replacement gives for the match `range` of `text` (EDIT-139). Plain modes: the
/// replacement as typed. Regex mode: `$1`, `${1}`, `${name}`, `$&`, `$0`, `$$`, `\n`, `\t`, `\\`.
pub fn expand(query: &Query, text: &str, range: Range<usize>, replacement: &str) -> String {
    if !query.regex {
        return replacement.to_string();
    }
    let re = compile(query).ok();
    let (hay, base) = scope(text, query);
    let caps = re.as_ref().and_then(|re| {
        let from = range.start.checked_sub(base)?;
        re.captures_at(hay, from).filter(|c| c.get(0).is_some_and(|m| m.start() == from && m.end() + base == range.end))
    });
    let whole = text.get(range).unwrap_or("");
    let group = |i: usize| -> &str {
        match &caps {
            Some(c) => c.get(i).map_or("", |m| m.as_str()),
            None if i == 0 => whole,
            None => "",
        }
    };
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let chars: Vec<char> = replacement.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (c, next) {
            ('\\', Some('n')) => {
                out.push_str(eol);
                i += 2;
            }
            ('\\', Some('t')) => {
                out.push('\t');
                i += 2;
            }
            ('\\', Some('\\')) => {
                out.push('\\');
                i += 2;
            }
            ('$', Some('$')) => {
                out.push('$');
                i += 2;
            }
            ('$', Some('&')) => {
                out.push_str(group(0));
                i += 2;
            }
            ('$', Some(d)) if d.is_ascii_digit() => {
                let digits: String = chars[i + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = digits.parse() {
                    out.push_str(group(n));
                }
                i += 1 + digits.len();
            }
            ('$', Some('{')) => match chars[i + 2..].iter().position(|&c| c == '}') {
                Some(len) if len > 0 => {
                    let name: String = chars[i + 2..i + 2 + len].iter().collect();
                    let value = match name.parse::<usize>() {
                        Ok(n) => group(n),
                        Err(_) => caps.as_ref().and_then(|c| c.name(&name)).map_or("", |m| m.as_str()),
                    };
                    out.push_str(value);
                    i += len + 3;
                }
                _ => {
                    out.push(c);
                    i += 1;
                }
            },
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// The text after replacing some matches (EDIT-139), and where each replacement stands in it.
#[derive(Debug, PartialEq, Eq)]
pub struct Replaced {
    pub text: String,
    /// The byte range of each replacement in `text`, in the order of the matches given.
    pub spans: Vec<Range<usize>>,
}

impl Replaced {
    /// Where the byte `at` of the old text stands now: moved by the replacements before it; one inside a replaced match
    /// goes to the end of its replacement.
    pub fn map(&self, matches: &[Range<usize>], at: usize) -> usize {
        let mut shift: isize = 0;
        for (m, span) in matches.iter().zip(&self.spans) {
            if at < m.end {
                return if at <= m.start { (at as isize + shift) as usize } else { span.end };
            }
            shift = span.end as isize - m.end as isize;
        }
        (at as isize + shift) as usize
    }
}

/// Replace `matches` (as `find_all` found them in `text`) by `replacement` (EDIT-139): the text between them, its line ends
/// and everything else stay as they are, and a replacement is never searched again.
pub fn replace(query: &Query, text: &str, matches: &[Range<usize>], replacement: &str) -> Replaced {
    let mut out = String::with_capacity(text.len());
    let mut spans = Vec::with_capacity(matches.len());
    let mut at = 0;
    for m in matches {
        out.push_str(&text[at..m.start]);
        let from = out.len();
        out.push_str(&expand(query, text, m.clone(), replacement));
        spans.push(from..out.len());
        at = m.end;
    }
    out.push_str(&text[at..]);
    Replaced { text: out, spans }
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

    // spec: OWN-021
    #[test]
    fn own_021_a_find_never_selects_the_check_line_and_finds_the_text_of_a_block() {
        let note = "shale in the text\n\n<!-- shale: mine -->\nshale in my version\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n";
        let found = ranges(note, &q("shale"));
        assert!(found.iter().all(|r| !note[r.clone()].is_empty()) && !found.iter().any(|r| r.start >= note.rfind("<!-- shale: check").unwrap()), "{found:?}");
        assert!(found.iter().any(|r| note[..r.start].ends_with("my version\n") || note[r.clone()] == *"shale" && note[r.end..].starts_with(" in my version")), "the text of a block is found");
        assert_eq!(ranges("plain 0123456789abcdef", &q("0123456789abcdef")).len(), 1);
        assert_eq!(ranges(note, &q("0123456789abcdef")), Vec::<Range<usize>>::new(), "the value is no text");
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

    fn expanded(text: &str, query: &Query, replacement: &str) -> String {
        let first = find_all(text, query).unwrap().matches[0].clone();
        expand(query, text, first, replacement)
    }

    // spec: EDIT-139
    #[test]
    fn edit_139_expand_gives_the_replacement_of_one_match() {
        assert_eq!(expanded("John Smith", &rx(r"(\w+) (\w+)"), "$2, $1"), "Smith, John");
        assert_eq!(expanded("John Smith", &rx(r"(\w+) (\w+)"), "${2}x${1}"), "SmithxJohn");
        assert_eq!(expanded("a.b", &q("a.b"), "$1 \\n $&"), "$1 \\n $&", "plain modes are literal");
        assert_eq!(expanded("ab", &rx("a|(z)b"), "[$1]"), "[]", "a group that took no part gives nothing");
        assert_eq!(expanded("ab", &rx("ab"), "[$7]"), "[]");
    }

    // spec: EDIT-139
    #[test]
    fn edit_139_expand_handles_ampersand_named_groups_and_escapes() {
        assert_eq!(expanded("abc", &rx("b"), "<$&|$0|$$>"), "<b|b|$>");
        assert_eq!(expanded("k=v", &rx(r"(?P<key>\w)=(?P<val>\w)"), "${val}=${key}"), "v=k");
        assert_eq!(expanded("x", &rx("x"), "a\\nb\\tc\\\\d\\q$"), "a\nb\tc\\d\\q$");
        assert_eq!(expanded("x\r\ny", &rx("x"), "a\\nb"), "a\r\nb", "a CRLF note gets CRLF");
        assert_eq!(expanded("x", &rx("x"), "${nope}${"), "${");
    }

    // spec: EDIT-139
    #[test]
    fn edit_139_replacing_all_keeps_line_ends_and_multibyte_text() {
        let text = "äb\r\näb\r\n";
        let query = rx("(ä)b");
        let mut out = text.to_string();
        for m in find_all(text, &query).unwrap().matches.iter().rev() {
            let with = expand(&query, text, m.clone(), "$1-x");
            out.replace_range(m.clone(), &with);
        }
        assert_eq!(out, "ä-x\r\nä-x\r\n");
    }

    // spec: EDIT-139
    #[test]
    fn edit_139_replace_puts_the_replacements_in_and_maps_positions() {
        let text = "a-a-a";
        let query = q("a");
        let found = find_all(text, &query).unwrap().matches;
        let r = replace(&query, text, &found, "bb");
        assert_eq!(r.text, "bb-bb-bb");
        assert_eq!(r.spans, vec![0..2, 3..5, 6..8]);
        assert_eq!([0, 1, 2, 3, 5].map(|at| r.map(&found, at)), [0, 2, 3, 5, 8]);
        // a position inside a long match goes to the end of its replacement
        let one: Vec<Range<usize>> = std::iter::once(1..4).collect();
        let long = replace(&q("abc"), "xabcx", &one, "Z");
        assert_eq!(long.map(&one, 2), 2);
        assert_eq!(long.text, "xZx");
        // a replacement is not searched again
        let first: Vec<Range<usize>> = std::iter::once(0..1).collect();
        let again = replace(&q("a"), "a", &first, "aa");
        assert_eq!(again.text, "aa");
        // no matches: the text as it is
        assert_eq!(replace(&query, text, &[], "x").text, text);
    }
}
