//! A note for an export or a publishing path (OWN-020): without the check line, the marker lines and what is between them.

use super::blocks::spans;
use super::line::{is_cut, is_shaped, unglue};

/// Whether a line may start a part of any note an export reads: a heading, or a line that ends in the block id of a chat message. The export does not know the kind of the note, so
/// it takes the wider rule: a marker pair is only a block when no such line lies between its two markers (a stray marker is then text, and nothing is cut away across a heading).
pub fn export_start(l: &str) -> bool {
    let h = l.trim_start_matches('#');
    (l.starts_with('#') && l.len() - h.len() <= 6 && h.starts_with(' ')) || crate::chat::archive::render::anchor_of_line(l).is_some()
}

/// [`strip`] for an export that does not know what kind of note it reads.
pub fn strip_for_export(text: &str) -> (String, usize) {
    strip(text, &export_start)
}

/// The text of a note as an export may use it, and how many of the person's versions (blocks) were left out. A block is taken out with the one
/// empty line before it; every check line outside a block goes.
pub fn strip(text: &str, is_start: &dyn Fn(&str) -> bool) -> (String, usize) {
    let text = unglue(text, is_start);
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = spans(&lines, is_start);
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
    (out.join("\n"), spans.len())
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
    let spans = spans(&lines, &export_start);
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
        let (out, left) = strip(&note, &|l| l.starts_with("## "));
        assert_eq!(left, 2);
        assert_eq!(out, "## a\nbody\n\n## b\nmore\n");
        assert!(!out.contains("shale") && !out.contains("my version"));
        let (plain, none) = strip("just text\n", &|_| false);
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
}
