//! The FTS5 query of what a person typed (NAV-023, EXT-073, #1044): mail search and the post index
//! both build their query here, in the core, so that neither source uses the other. Search text
//! never reaches the FTS5 query language raw.

/// At most this many terms and characters of a search are used.
pub(crate) const MAX_TERMS: usize = 24;
const MAX_QUERY_CHARS: usize = 512;

/// Turn what a person typed into an FTS5 query that cannot be anything but text: plain words
/// and "quoted phrases" become quoted phrases (all must match), and a field prefix in front of a
/// word or phrase limits it to that field; `fields` pairs each prefix a person may type with the
/// FTS5 column (the mail's [`FIELDS`], MAIL-012, or the post index's, SOC-031). `-`, `NEAR`,
/// `AND`, `OR`, `NOT`, `:` and brackets are plain text for the tokenizer. None if there is
/// nothing to search for.
///
/// Every plain word (not a "phrase") is a prefix term, also after a field prefix (`meet` and
/// `from:ann` become `"meet"*` and `from : "ann"*`), and `*` and `?` in it are wildcards as far
/// as FTS5 can do them (NAV-023): the word is cut before the first wildcard and what is left of
/// it is the prefix (`mee*`, `mee?ing` and `meeting*` all become prefix queries). FTS5 cannot
/// match the end of a word or one letter, so `?` and an inner `*` give more than the pattern
/// says, and a word that starts with a wildcard is left out. A "quoted phrase" stays exact.
pub fn fts_query_wild(input: &str, fields: &[(&str, &str)]) -> Option<String> {
    let chars: Vec<char> = input.chars().take(MAX_QUERY_CHARS).collect();
    let mut terms: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() && terms.len() < MAX_TERMS {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let mut column: Option<&str> = None;
        let mut text = String::new();
        let mut prefix = false;
        if chars[i] != '"' {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '"' {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            match word.split_once(':').and_then(|(f, rest)| fields.iter().find(|(n, _)| f.eq_ignore_ascii_case(n)).map(|(_, col)| (*col, rest))) {
                Some((col, rest)) if i < chars.len() && chars[i] == '"' && rest.is_empty() => {
                    column = Some(col);
                }
                Some((col, rest)) => {
                    column = Some(col);
                    text = rest.to_string();
                }
                None => text = word,
            }
            if let Some(at) = text.find(['*', '?']) {
                text.truncate(at);
            }
            prefix = true;
        }
        if i < chars.len() && chars[i] == '"' && text.is_empty() {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            text = chars[start..i].iter().collect();
            prefix = false; // a phrase stays exact
            i += 1; // the closing quote (or the end)
        }
        if !text.chars().any(|c| c.is_alphanumeric()) {
            continue; // nothing the tokenizer would keep
        }
        let quoted = format!("\"{}\"{}", text.replace('"', "\"\""), if prefix { "*" } else { "" });
        terms.push(match column {
            Some(col) => format!("{col} : {quoted}"),
            None => quoted,
        });
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-073
    #[test]
    fn the_columns_come_from_the_caller() {
        let fields = [("who", "author")];
        assert_eq!(fts_query_wild("who:ann hi", &fields).as_deref(), Some("author : \"ann\"* \"hi\"*"));
        assert_eq!(fts_query_wild("from:ann", &fields).as_deref(), Some("\"from:ann\"*"), "a prefix the caller does not know is text");
        assert_eq!(fts_query_wild(" ", &fields), None);
    }
}
