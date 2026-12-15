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
}
