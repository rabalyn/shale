//! A note for an export or a publishing path (OWN-020): without the check line, the marker lines and what is between them.

use super::blocks::spans;
use super::line::{is_cut, is_shaped, unglue};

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
