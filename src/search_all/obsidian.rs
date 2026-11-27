//! Obsidian's search, translated into the query language (QUERY-039, ADR-0052). [`from_obsidian`]
//! reads a search as the Search page of Obsidian's help describes it and writes the text of a query of
//! QUERY-001 to QUERY-006 that finds the same notes; a part it cannot read is an error that names it.
//!
//! What differs in the reading of a bare word: in Obsidian `milk run` is two words, both in the
//! note; in Shale a run of plain words is one phrase. The translation puts an `AND` between them.

use super::query::{Checked, QueryError};
use crate::search_sources::Prefixes;

/// One piece of an Obsidian search.
#[derive(Debug, PartialEq)]
enum Piece {
    Open,
    Close,
    Or,
    /// a word, a quoted phrase, a bracket or a regular expression, as the text of a query term
    Atom(String),
    /// a minus before the next piece
    Not,
}

/// The text of a Shale query that finds what the Obsidian search `text` finds.
pub fn from_obsidian(text: &str) -> Result<String, String> {
    let pieces = pieces(text)?;
    let mut out: Vec<String> = Vec::new();
    // whether the last thing written ends a term (an AND goes before the next one)
    let mut after_term = false;
    for piece in pieces {
        match piece {
            Piece::Or => {
                out.push("OR".into());
                after_term = false;
            }
            Piece::Close => {
                out.push(")".into());
                after_term = true;
            }
            Piece::Open => {
                if after_term {
                    out.push("AND".into());
                }
                out.push("(".into());
                after_term = false;
            }
            Piece::Not => {
                if after_term {
                    out.push("AND".into());
                }
                out.push("NOT".into());
                after_term = false;
            }
            Piece::Atom(atom) => {
                if after_term {
                    out.push("AND".into());
                }
                out.push(atom);
                after_term = true;
            }
        }
    }
    let translated = out.join(" ").replace("( ", "(").replace(" )", ")");
    match Checked::lane(&translated, Prefixes::default()).error() {
        Some(QueryError { reason, .. }) => Err(reason.clone()),
        None => Ok(translated),
    }
}

/// Cut the search into pieces and translate each term.
fn pieces(text: &str) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let c = text[i..].chars().next().expect("inside the text");
        if c.is_whitespace() {
            i += c.len_utf8();
        } else if c == '(' {
            out.push(Piece::Open);
            i += 1;
        } else if c == ')' {
            out.push(Piece::Close);
            i += 1;
        } else if c == '-' && text[i + 1..].starts_with('(') {
            out.push(Piece::Not);
            i += 1;
        } else {
            let (negated, start) = if c == '-' && text[i + 1..].chars().next().is_some_and(|n| !n.is_whitespace()) { (true, i + 1) } else { (false, i) };
            // (the operator is the word OR in upper case, on its own)
            let word_end = text[start..].find(|c: char| c.is_whitespace() || c == '(' || c == ')').map_or(text.len(), |p| start + p);
            if !negated && &text[start..word_end] == "OR" {
                out.push(Piece::Or);
                i = word_end;
                continue;
            }
            let (end, atom) = term(text, start)?;
            if negated {
                out.push(Piece::Not);
            }
            out.push(Piece::Atom(atom));
            i = end;
        }
    }
    Ok(out)
}

/// The term that starts at `at`: where it ends and its text in the query language.
fn term(text: &str, at: usize) -> Result<(usize, String), String> {
    let rest = &text[at..];
    if rest.starts_with('"') {
        let end = quote_end(text, at).ok_or_else(|| "the quote is not closed".to_string())?;
        return Ok((end, phrase(&text[at + 1..end - 1])?));
    }
    if rest.starts_with('[') {
        let end = text[at..].find(']').map(|p| at + p + 1).ok_or_else(|| "the [ is not closed".to_string())?;
        return Ok((end, property(&text[at + 1..end - 1])?));
    }
    // a word: up to white space or a parenthesis, but the value of a field may be quoted or in parentheses
    let mut end = at;
    let mut chars = rest.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_whitespace() || c == ')' {
            break;
        }
        if c == '(' {
            // `line:(a b)`: the parentheses are the value of the field
            if text[at..at + i].ends_with(':') {
                let close = text[at + i..].find(')').map(|p| at + i + p + 1).ok_or_else(|| "the ( is not closed".to_string())?;
                end = close;
                while chars.peek().is_some_and(|(k, _)| at + k < close) {
                    chars.next();
                }
                continue;
            }
            break;
        }
        if c == '"' && text[at..at + i].ends_with(':') {
            let close = quote_end(text, at + i).ok_or_else(|| "the quote is not closed".to_string())?;
            end = close;
            while chars.peek().is_some_and(|(k, _)| at + k < close) {
                chars.next();
            }
            continue;
        }
        if c == '/' && (i == 0 || text[at..at + i].ends_with(':')) {
            if let Some(close) = slash_end(text, at + i) {
                end = close;
                while chars.peek().is_some_and(|(k, _)| at + k < close) {
                    chars.next();
                }
                continue;
            }
        }
        end = at + i + c.len_utf8();
    }
    let word = &text[at..end];
    Ok((end, word_term(word)?))
}

/// The byte after the quote that closes the one at `open`; `\"` is a quote inside.
fn quote_end(text: &str, open: usize) -> Option<usize> {
    let mut chars = text[open + 1..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => return Some(open + 1 + i + 1),
            _ => {}
        }
    }
    None
}

/// The byte after the `/` that closes the regular expression at `open`, when a space, a parenthesis
/// or the end follows it.
fn slash_end(text: &str, open: usize) -> Option<usize> {
    let mut chars = text[open + 1..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '/' => {
                let end = open + 1 + i + 1;
                return text[end..].chars().next().is_none_or(|n| n.is_whitespace() || n == ')' || n == '(').then_some(end);
            }
            _ => {}
        }
    }
    None
}

/// A quoted phrase; Shale's quotes have no escape, so a quote inside cannot be written.
fn phrase(inner: &str) -> Result<String, String> {
    let inner = inner.replace("\\\"", "\"");
    if inner.contains('"') {
        return Err("a quote inside a phrase cannot be written in a query".into());
    }
    Ok(format!("\"{inner}\""))
}

/// `[prop]`, `[prop:null]`, `[prop:value]`, `[prop:a OR b]` (the text between the brackets).
fn property(inner: &str) -> Result<String, String> {
    let inner = inner.trim();
    let (key, value) = inner.split_once(':').map_or((inner, None), |(k, v)| (k.trim(), Some(v.trim())));
    if key.is_empty() || key.contains(char::is_whitespace) {
        return Err(format!("[{inner}] is not a property"));
    }
    let Some(value) = value else { return Ok(format!("[{key}]")) };
    if value.is_empty() {
        return Err(format!("[{key}:] has no value"));
    }
    let values: Vec<&str> = value.split(" OR ").map(str::trim).collect();
    if values.iter().any(|v| v.is_empty()) {
        return Err(format!("[{inner}] has an empty value"));
    }
    let terms: Vec<String> = values.iter().map(|v| format!("[{key}:{}]", v.trim_matches('"'))).collect();
    Ok(if terms.len() == 1 { terms[0].clone() } else { format!("({})", terms.join(" OR ")) })
}

/// A word that is no phrase and no bracket: a search operator of Obsidian, a regular expression, or
/// text. Text that the query language would read as a field is quoted, so that it stays text.
fn word_term(word: &str) -> Result<String, String> {
    if word.len() >= 2 && word.starts_with('/') && word.ends_with('/') {
        return Ok(word.to_string());
    }
    if let Some((key, value)) = word.split_once(':') {
        let key_lower = key.to_lowercase();
        match key_lower.as_str() {
            "tag" => {
                let tag = value.trim_start_matches('#');
                return if tag.is_empty() { Err("tag: needs a tag".into()) } else { Ok(format!("#{tag}")) };
            }
            "content" => return if value.is_empty() { Err("content: needs a word".into()) } else { Ok(quote(value)) },
            "path" | "file" | "line" | "block" | "section" | "task" | "task-todo" | "task-done" | "match-case" | "ignore-case" => {
                return if value.is_empty() { Err(format!("{key_lower}: needs a value")) } else { Ok(format!("{key_lower}:{value}")) };
            }
            _ => {}
        }
    }
    Ok(quote(word))
}

/// `word` as text of the query language: quoted unless it is plain.
fn quote(word: &str) -> String {
    if word.contains('"') {
        return word.to_string();
    }
    let plain = !word.contains(':') && !word.starts_with(['#', '[', '/', '-']) && !matches!(word, "blocked" | "blocking" | "orphan" | "no-backlinks" | "AND" | "OR" | "NOT");
    if plain {
        word.to_string()
    } else {
        format!("\"{word}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(text: &str) -> String {
        from_obsidian(text).unwrap_or_else(|e| panic!("{text:?}: {e}"))
    }

    // spec: QUERY-039
    #[test]
    fn query_039_the_operators_of_the_search_page_are_translated() {
        assert_eq!(t("tag:#project file:meeting"), "#project AND file:meeting");
        assert_eq!(t("tag:work"), "#work");
        assert_eq!(t("path:\"Daily Notes\" content:salt"), "path:\"Daily Notes\" AND salt");
        assert_eq!(t("milk run"), "milk AND run", "two words, not a phrase");
        assert_eq!(t("\"milk run\""), "\"milk run\"");
        assert_eq!(t("a OR b c"), "a OR b AND c");
        assert_eq!(t("(a OR b) -c"), "(a OR b) AND NOT c");
        assert_eq!(t("-(a b)"), "NOT (a AND b)");
        assert_eq!(t("-tag:#x"), "NOT #x");
        assert_eq!(t("line:(mix flour)"), "line:(mix flour)");
        assert_eq!(t("block:(a b) section:(c d) task-todo:buy"), "block:(a b) AND section:(c d) AND task-todo:buy");
        assert_eq!(t("match-case:HTML ignore-case:x"), "match-case:HTML AND ignore-case:x");
        assert_eq!(t("/\\d{4}-\\d{2}/ path:/^Daily/"), "/\\d{4}-\\d{2}/ AND path:/^Daily/");
        assert_eq!(t(""), "");
    }

    // spec: QUERY-039
    #[test]
    fn query_039_properties_in_brackets_are_terms_of_their_own() {
        assert_eq!(t("[status]"), "[status]");
        assert_eq!(t("[status:null]"), "[status:null]");
        assert_eq!(t("[status:done]"), "[status:done]");
        assert_eq!(t("[status:todo OR doing]"), "([status:todo] OR [status:doing])");
        assert_eq!(t("[duration:\"5\"]"), "[duration:5]");
    }

    // spec: QUERY-039
    #[test]
    fn query_039_a_word_that_would_be_a_field_in_shale_stays_text() {
        assert_eq!(t("blocked"), "\"blocked\"");
        assert_eq!(t("status:done"), "\"status:done\"", "Obsidian has no field of that name: it is text");
        assert_eq!(t("12:30"), "\"12:30\"");
    }

    // spec: QUERY-039
    #[test]
    fn query_039_what_cannot_be_read_names_its_part() {
        assert!(from_obsidian("\"open").unwrap_err().contains("quote"));
        assert!(from_obsidian("[status").unwrap_err().contains("["));
        assert!(from_obsidian("line:(a b").unwrap_err().contains("("));
        assert!(from_obsidian("(a").unwrap_err().contains("not closed"));
        assert!(from_obsidian("a OR").is_err());
        assert!(from_obsidian("file:").unwrap_err().contains("file:"));
        assert!(from_obsidian("/(/").unwrap_err().contains("regular expression"));
    }
}
