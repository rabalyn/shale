//! A note for an export or a publishing path (OWN-020): without the check line, the marker lines and what is between them.

use super::line::{is_cut, is_shaped, unglue};

/// Whether a line may start a part of any note an export reads: a heading, or a line that ends in the block id of a chat message. It is only used to tell where text was glued
/// to the check line; **blocks are not paired by it** (see [`pairs`]).
pub fn export_start(l: &str) -> bool {
    let h = l.trim_start_matches('#');
    (l.starts_with('#') && l.len() - h.len() <= 6 && h.starts_with(' ')) || super::canon::anchor_of_line(l).is_some()
}

/// What is after `<!--` of a marker-shaped line, case and spaces ignored: `mine -->`, `/mine -->`. None when the line is no marker of a block (the check line, another
/// `shale:` comment, a line the person escaped with a backslash).
fn marker_word(line: &str) -> Option<(bool, String)> {
    let t = line.trim().strip_prefix("<!--")?.trim_start();
    let (closing, t) = match t.strip_prefix('/') {
        Some(r) => (true, r.trim_start()),
        None => (false, t),
    };
    let t = t.get(..6).filter(|s| s.eq_ignore_ascii_case("shale:")).map(|_| t[6..].trim_start())?;
    t.get(..4).filter(|s| s.eq_ignore_ascii_case("mine")).map(|_| (closing, t[4..].to_ascii_lowercase()))
}

/// Whether a line is one the readers of this module take for something of theirs: a marker of a block (any case, spacing or tail, with or without the `-->`), the
/// check line or a cut one. **The one answer**: the scan of the comments (`markdown::comments`) takes a `<!--` for a marker of this family exactly when this says so of its
/// line and the `<!--` is the first thing on it; everywhere else the same words are a comment, which an export strips.
pub(crate) fn is_marker_line(line: &str) -> bool {
    marker_word(line).is_some() || is_shaped(line.trim_end_matches('\r')) || is_cut(line)
}

/// Whether a text has a line that is a marker of a block, in any spacing, or the check line: the text an export must not read as it is.
pub fn mentions_marker(text: &str) -> bool {
    text.contains("<!-- shale: check") || (text.as_bytes().windows(5).any(|w| w.eq_ignore_ascii_case(b"shale")) && text.lines().any(is_marker_line))
}

/// The line, 1 based, of a marker that has no partner: an opening one that is never closed, or a closing one that was never opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unpaired {
    pub line: usize,
}

/// The blocks of a text for an export, as `(opening line, closing line)`: an opening marker of **any spacing or indent** (the shape of `blocks::is_marker_shaped`, not
/// escaped) pairs with the next closing one **whatever lies between them** (a heading, a block id, a code fence: it is all the person's). A marker-shaped line that has no
/// partner means that Shale cannot tell what is private: `Err`, and the note is not exported, sent or published (the caller says which note and which line).
pub fn pairs(lines: &[&str]) -> Result<Vec<(usize, usize)>, Unpaired> {
    let mut out = vec![];
    let mut open: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        match marker_word(l) {
            Some((true, _)) => match open.take() {
                Some(o) => out.push((o, i)),
                None => return Err(Unpaired { line: i + 1 }),
            },
            Some((false, _)) => {
                open.get_or_insert(i);
            }
            None => {}
        }
    }
    match open {
        Some(o) => Err(Unpaired { line: o + 1 }),
        None => Ok(out),
    }
}

/// [`strip`] for an export that does not know what kind of note it reads.
pub fn strip_for_export(text: &str) -> Result<(String, usize), Unpaired> {
    strip(text, &export_start)
}

/// The text of a note as an export may use it, and how many of the person's versions (blocks) were left out. A block is taken out with the one
/// empty line before it; every check line outside a block goes. `Err` when a marker has no partner (see [`pairs`]).
pub fn strip(text: &str, is_start: &dyn Fn(&str) -> bool) -> Result<(String, usize), Unpaired> {
    let text = unglue(text, is_start);
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = pairs(&lines)?;
    let last = lines.iter().rposition(|l| !l.trim().is_empty());
    let mut out: Vec<&str> = vec![];
    let mut i = 0;
    while i < lines.len() {
        if let Some(&(_, close)) = spans.iter().find(|s| s.0 == i) {
            if out.last() == Some(&"") {
                out.pop();
            }
            i = close + 1;
        } else {
            if !(is_shaped(lines[i]) || (Some(i) == last && is_cut(lines[i]))) {
                out.push(lines[i]);
            }
            i += 1;
        }
    }
    while out.len() > 1 && out.last() == Some(&"") && out[out.len() - 2].is_empty() {
        out.pop();
    }
    Ok((out.join("\n"), spans.len()))
}

/// Which lines (0 based) of a text are private: the lines of the blocks of the person's, the check line, and **every line** when a marker has no partner (nothing can be told
/// to be public then). What an export may show of a note by line number (the lines a query block lists under it) is the lines that are not.
pub fn private_lines(text: &str) -> Vec<bool> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<bool> = lines.iter().map(|l| is_shaped(l.trim_end_matches('\r'))).collect();
    match pairs(&lines) {
        Ok(spans) => spans.iter().for_each(|s| out[s.0..=s.1].iter_mut().for_each(|b| *b = true)),
        Err(_) => out.iter_mut().for_each(|b| *b = true),
    }
    out
}

/// The lines of a note as a search reads them: the check line is an empty line (the line numbers stay, a hit is never in it); a block of the person's is text like any other.
pub fn search_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(|l| if is_shaped(l) { "" } else { l })
}

/// The byte ranges of the check lines of a text (a find never selects one): the lines that have the exact shape of it, wherever they stand.
pub fn check_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    if !text.contains("<!-- shale: check") {
        return vec![];
    }
    let mut at = 0;
    let mut out = vec![];
    for l in text.split_inclusive('\n') {
        if is_shaped(l.trim_end_matches(['\n', '\r'])) {
            out.push(at..at + l.len());
        }
        at += l.len();
    }
    out
}

/// What a count of words and characters reads: the text without its check line and the lines of the markers (the person's versions count: they are their words).
pub fn for_counting(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("<!-- shale:") && !text.contains("<!-- /shale:") {
        return std::borrow::Cow::Borrowed(text);
    }
    let marker = |l: &str| l == super::blocks::OPEN || l == super::blocks::CLOSE;
    std::borrow::Cow::Owned(text.split_inclusive('\n').filter(|l| !(is_shaped(l.trim_end_matches(['\n', '\r'])) || marker(l.trim_end_matches(['\n', '\r'])))).collect())
}

/// The note as the reading view draws it, **with every byte offset kept** (the reading view reads links and folds by offset): the check line and the closing marker are
/// spaces, the opening marker says "Your version" (padded with spaces to its length), and what is between the markers is drawn as the text it is.
pub fn mask_for_reading(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("<!-- shale:") && !text.contains("<!-- /shale:") {
        return std::borrow::Cow::Borrowed(text);
    }
    let lines: Vec<&str> = text.split('\n').collect();
    // (a marker without a partner is left as it is in the person's own view)
    let spans = pairs(&lines).unwrap_or_default();
    let caption = "*Your version*";
    let out: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let body = l.trim_end_matches('\r');
            let tail = &l[body.len()..];
            let blank = |n: usize| format!("{}{tail}", " ".repeat(n));
            if spans.iter().any(|s| s.0 == i) {
                format!("{caption}{}{tail}", " ".repeat(body.len().saturating_sub(caption.len())))
            } else if spans.iter().any(|s| s.1 == i) || (is_shaped(body) && !spans.iter().any(|s| s.0 < i && i < s.1)) {
                blank(body.len())
            } else {
                (*l).to_string()
            }
        })
        .collect();
    std::borrow::Cow::Owned(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::blocks::make;
    use crate::own::line::{attach, Entry};

    // spec: OWN-020
    #[test]
    fn own_020_the_output_has_no_line_no_marker_and_no_block_and_says_how_many_were_left_out() {
        let e = vec![Entry { id: "a".into(), value: "0123456789abcdef".into() }];
        let note = attach(&format!("## a\nbody\n\n{}\n\n{}\n\n## b\nmore\n", make("my version of a mail"), make("another")), &e);
        let (out, left) = strip(&note, &|l| l.starts_with("## ")).unwrap();
        assert_eq!(left, 2);
        assert_eq!(out, "## a\nbody\n\n## b\nmore\n");
        assert!(!out.contains("shale") && !out.contains("my version"));
        let (plain, none) = strip("just text\n", &|_| false).unwrap();
        assert_eq!((plain.as_str(), none), ("just text\n", 0));
    }

    // spec: OWN-021
    #[test]
    fn own_021_search_count_find_and_reading_see_the_text_of_a_block_and_never_the_check_line() {
        let e = vec![Entry { id: "a".into(), value: "0123456789abcdef".into() }];
        let note = attach(&format!("# T\n\nbody\n\n{}\n", make("my version with #tag and [[Link]]")), &e);
        // search: the block is text, the line is an empty line, the line numbers stay
        let lines: Vec<&str> = search_lines(&note).collect();
        assert!(lines.iter().any(|l| l.contains("#tag")) && lines.iter().all(|l| !l.contains("shale: check")) && lines.len() == note.lines().count());
        // find: the line is no match
        let r = check_ranges(&note);
        assert_eq!(r.len(), 1);
        assert!(note[r[0].clone()].starts_with("<!-- shale: check") && check_ranges("plain\n").is_empty());
        // count: no line, no marker lines, the words of the block
        let counted = for_counting(&note);
        assert!(!counted.contains("shale") && counted.contains("my version") && matches!(for_counting("plain"), std::borrow::Cow::Borrowed(_)));
        // reading: the same length, the line and the closing marker are blank, the opening says what the block is
        let shown = mask_for_reading(&note);
        assert_eq!(shown.len(), note.len());
        assert!(!shown.contains("shale") && shown.contains("*Your version*") && shown.contains("my version with #tag"), "{shown}");
        assert_eq!(shown.lines().count(), note.lines().count());
        let crlf = note.replace('\n', "\r\n");
        assert_eq!(mask_for_reading(&crlf).len(), crlf.len());
    }

    // spec: OWN-020
    #[test]
    fn own_020_a_marker_of_any_spacing_pairs_with_the_next_closing_one_whatever_lies_between_and_a_marker_without_a_partner_fails_the_export() {
        let out = |b: &str| strip_for_export(&format!("# T\n\nHi ^m-0123456789abcdef\n\n{b}\n\nmore\n"));
        for inner in ["## my notes\nSECRET", "SECRET\n\n# x\nSECRET", "**Ann** · 10:00 ^m-0123456789abcdef\n\nSECRET", "```\nSECRET", "```\nSECRET\n```"] {
            let (text, left) = out(&make(inner)).unwrap();
            assert!(!text.contains("SECRET") && left == 1, "{inner:?} -> {text:?}");
        }
        let crlf = format!("# T\n\nHi\n\n{}\n\nmore\n", make("SECRET")).replace('\n', "\r\n");
        let (text, left) = strip_for_export(&crlf).unwrap();
        assert!(!text.contains("SECRET") && left == 1, "{text:?}");
        // spaced and indented markers pair as well
        let (text, left) = strip_for_export("# T\n\n- Hi\n  <!-- shale: mine -->\n  SECRET\n  <!-- /shale: mine -->\n\n<!--shale:mine--> \nTWO\n<!--  /shale: MINE  -->\n").unwrap();
        assert!(!text.contains("SECRET") && !text.contains("TWO") && left == 2, "{text:?}");
        // no partner: no text goes out, and the line is named
        assert_eq!(strip_for_export("# T\n\nHi\n\n<!-- shale: mine -->\nSECRET\n"), Err(Unpaired { line: 5 }));
        assert_eq!(strip_for_export("# T\n\nSECRET\n<!-- /shale: mine -->\n"), Err(Unpaired { line: 4 }));
        assert_eq!(strip_for_export("a\n<!-- shale: mine -->\nx\n<!-- /shale: mine -->\n<!-- /shale: mine -->\n"), Err(Unpaired { line: 5 }));
        // an escaped marker is text, the check line and other `shale:` comments are no markers
        assert!(strip_for_export("a\n\\<!-- shale: mine -->\nb\n<!-- shale: bibliography -->\n").is_ok());
        // the reading view uses the same pairing
        let note = format!("# T\n\n{}\n", make("## a\nx"));
        let shown = mask_for_reading(&note);
        assert!(!shown.contains("shale") && shown.contains("Your version"), "{shown}");
    }
}
