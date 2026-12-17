//! The person's version of a part between two marker lines (OWN-006, OWN-007, OWN-008, OWN-009).

/// The line that opens a block.
pub const OPEN: &str = "<!-- shale: mine -->";
/// The line that closes a block.
pub const CLOSE: &str = "<!-- /shale: mine -->";

fn exact(line: &str, marker: &str) -> bool {
    line.strip_suffix('\r').unwrap_or(line) == marker
}

/// The blocks of a text as (line of the opening marker, line of the closing marker), found by the shape of the lines only, never by code
/// fences (OWN-006). An opening marker pairs with the next closing one when no other opening marker and no start of a part lies
/// between them; anything else is no marker. `is_start` says whether a line starts a part (a heading of a section, a line with a block id).
pub fn spans(lines: &[&str], is_start: &dyn Fn(&str) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        let l = *l;
        if exact(l, OPEN) {
            open = Some(i);
        } else if exact(l, CLOSE) {
            if let Some(o) = open.take() {
                out.push((o, i));
            }
        } else if is_start(l) {
            open = None;
        }
    }
    out
}

/// Whether a line is of the shape of a marker or of the check line, however it is spaced or cased: such a line of a text that is moved into a block
/// gets a backslash (OWN-007), and text from outside never has one.
pub fn is_marker_shaped(line: &str) -> bool {
    let t = line.trim_start();
    let Some(r) = t.strip_prefix("<!--") else { return false };
    let r = r.trim_start();
    let r = r.strip_prefix('/').unwrap_or(r).trim_start();
    r.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("shale:"))
}

/// `text` with a backslash before every line of the shape of a marker or of the check line (twice gives the same).
pub fn escape_markers(text: &str) -> String {
    text.split('\n')
        .map(|l| {
            if is_marker_shaped(l) {
                let indent = l.len() - l.trim_start().len();
                format!("{}\\{}", &l[..indent], &l[indent..])
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
/// The block that holds `inner`: the two marker lines around it, its marker-shaped lines made safe.
pub fn make(inner: &str) -> String {
    format!("{OPEN}\n{}\n{CLOSE}", escape_markers(inner.trim_matches('\n')))
}

/// A block as it stands in a note, with its marker lines and `inner` exactly as it was read (no line is changed: what is between the markers is the person's).
pub fn wrap(inner: &str) -> String {
    format!("{OPEN}\n{inner}\n{CLOSE}")
}

/// A block found in a text: before which line of the text without the blocks it stood, and what was between its markers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub before_line: usize,
    pub inner: String,
}

/// The lines from `from` on that are outside the blocks `spans`. A block that stood between two blank lines leaves one of them, so that taking a block out of a part (or
/// the person putting one in) does not change the part's text.
pub fn outside<'a>(lines: &[&'a str], spans: &[(usize, usize)], from: usize) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = vec![];
    let mut after_block = false;
    for (i, l) in lines.iter().enumerate().skip(from) {
        if spans.iter().any(|s| s.0 <= i && i <= s.1) {
            after_block = true;
            continue;
        }
        let skip = after_block && l.trim().is_empty() && out.last().is_none_or(|p| p.trim().is_empty());
        after_block = false;
        if !skip {
            out.push(l);
        }
    }
    out
}

/// The text without its blocks (the markers and what is between them), and the blocks. Every reader of parts reads this text (OWN-008).
pub fn extract(text: &str, is_start: &dyn Fn(&str) -> bool) -> (String, Vec<Found>) {
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = spans(&lines, is_start);
    let (mut out, mut found): (Vec<&str>, Vec<Found>) = (vec![], vec![]);
    let mut i = 0;
    while i < lines.len() {
        match spans.iter().find(|s| s.0 == i) {
            Some(&(o, c)) => {
                found.push(Found { before_line: out.len(), inner: lines[o + 1..c].join("\n") });
                i = c + 1;
            }
            None => {
                out.push(lines[i]);
                i += 1;
            }
        }
    }
    (out.join("\n"), found)
}

/// How the person's version of a part is made (OWN-009): which lines would be read as the structure of the note (they get a backslash),
/// and how the block id is cut from the end of a line.
pub struct Rules<'a> {
    pub is_structure: &'a dyn Fn(&str) -> bool,
    pub cut_id: &'a dyn Fn(&str) -> String,
}

impl Rules<'_> {
    /// The lines of a text as they stand in a block: the block id cut, a line of structure and a marker-shaped line with a backslash.
    pub fn lines(&self, text: &str) -> String {
        let cut: Vec<String> = text
            .split('\n')
            .map(|l| {
                let l = (self.cut_id)(l);
                if (self.is_structure)(&l) {
                    format!("\\{l}")
                } else {
                    l
                }
            })
            .collect();
        escape_markers(&cut.join("\n"))
    }
}

/// A heading line of a part as a bold line (no heading of the note is in it twice): `## 3. Max` is `**3. Max**`.
pub fn bold(heading: &str) -> String {
    let t = heading.trim().trim_start_matches('#').trim();
    format!("**{t}**")
}

/// Whether a block with this text is among `blocks` already (the same canonical text, OWN-009).
pub fn has(blocks: &[String], inner: &str) -> bool {
    let c = super::canon::canonical(inner);
    blocks.iter().any(|b| super::canon::canonical(b) == c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(l: &str) -> bool {
        l.starts_with("## ")
    }

    fn found(text: &str) -> (String, Vec<Found>) {
        extract(text, &start)
    }

    // spec: OWN-006
    #[test]
    fn own_006_a_pair_is_a_block_and_doubt_is_text() {
        let t = format!("## a\nbody\n\n{OPEN}\nmine\n{CLOSE}\n\n## b\nmore");
        let (rest, f) = found(&t);
        assert_eq!(rest, "## a\nbody\n\n\n## b\nmore");
        assert_eq!(f, vec![Found { before_line: 3, inner: "mine".into() }]);
        // a `\r` at the end is ignored, any other blank or an indent is not a marker
        let crlf = format!("## a\r\n{OPEN}\r\nx\r\n{CLOSE}\r\n");
        assert_eq!(found(&crlf).1.len(), 1);
        let indented = format!("## a\n {OPEN}\nx\n{CLOSE}\n");
        assert!(found(&indented).1.is_empty());
        let quoted = format!("## a\n> {OPEN}\nx\n> {CLOSE}\n");
        assert!(found(&quoted).1.is_empty());
    }

    // spec: OWN-006
    #[test]
    fn own_006_unbalanced_nested_and_half_deleted_markers_lose_no_text() {
        // a lone opening, a lone closing: text, nothing is taken out
        for t in [format!("## a\n{OPEN}\nmine\nmore"), format!("## a\nmine\n{CLOSE}\nmore")] {
            let (rest, f) = found(&t);
            assert!(f.is_empty() && rest == t, "{t:?}");
        }
        // nested: the later opening pairs, the earlier one stays text
        let nested = format!("## a\n{OPEN}\nouter\n{OPEN}\ninner\n{CLOSE}\ntail");
        let (rest, f) = found(&nested);
        assert_eq!(f, vec![Found { before_line: 3, inner: "inner".into() }]);
        assert!(rest.contains("outer") && rest.contains("tail") && rest.contains(OPEN));
        // half deleted: the closing marker of the first block is gone, the next part would be swallowed: no block at all
        let half = format!("## a\n{OPEN}\nmine\n\n## b\nbody b\n{OPEN}\nmine b\n{CLOSE}\n");
        let (rest, f) = found(&half);
        assert_eq!(f.len(), 1, "only the second block is a block");
        assert!(rest.contains("mine\n") && rest.contains("body b") && !rest.contains("mine b"));
        // every text line is either in the rest or inside a block
        for t in [&nested, &half] {
            let (rest, f) = found(t);
            for l in t.lines().filter(|l| !l.starts_with("<!--")) {
                assert!(rest.contains(l) || f.iter().any(|b| b.inner.contains(l)), "{l}");
            }
        }
    }

    // spec: OWN-006
    #[test]
    fn own_006_markers_inside_a_code_fence_are_read_by_their_shape() {
        let t = format!("## a\n```\n{OPEN}\nx\n{CLOSE}\n```\nafter");
        let (rest, f) = found(&t);
        assert_eq!(f.len(), 1, "fences are not tracked");
        assert!(rest.contains("```") && rest.contains("after"));
        // an unbalanced fence in front does not hide a real block
        let t = format!("## a\n```\nunclosed\n{OPEN}\nmine\n{CLOSE}\n");
        assert_eq!(found(&t).1.len(), 1);
    }

    // spec: OWN-007
    #[test]
    fn own_007_text_made_safe_has_no_exact_marker_and_a_block_made_of_it_is_one_block() {
        let hostile = format!("a\n{OPEN}\n  {CLOSE}\n<!--shale: check 1 sha256-64 a=b -->\n<!-- /SHALE: mine -->\nb");
        let safe = escape_markers(&hostile);
        assert!(safe.lines().all(|l| l != OPEN && l != CLOSE && !l.starts_with("<!--")), "{safe}");
        assert_eq!(escape_markers(&safe), safe, "twice gives the same");
        assert!(safe.contains("\\<!-- shale: mine -->") && safe.contains("a\n") && safe.ends_with("\nb"));
        let b = make(&hostile);
        let (rest, f) = found(&format!("## a\n{b}\n"));
        assert_eq!(f.len(), 1);
        assert!(!rest.contains("shale"), "{rest}");
        assert!(!is_marker_shaped("plain") && !is_marker_shaped("<!-- a comment -->") && is_marker_shaped("<!--shale:x"));
    }

    // spec: OWN-009
    #[test]
    fn own_009_the_persons_version_has_no_heading_and_no_block_id_and_no_line_of_structure() {
        let rules = Rules { is_structure: &|l| l.starts_with("#### "), cut_id: &|l| l.strip_suffix(" ^m-0123456789abcdef").unwrap_or(l).to_string() };
        assert_eq!(rules.lines("text ^m-0123456789abcdef\n#### 09:12 · Ben\n[[x]]"), "text\n\\#### 09:12 · Ben\n[[x]]");
        assert_eq!(bold("## 3. Max, 2026-10-14"), "**3. Max, 2026-10-14**");
        assert_eq!(bold("#### 09:12 · Ben Weber"), "**09:12 · Ben Weber**");
        assert!(has(&["a  \n\nb".to_string()], "\na\n\nb\n") && !has(&["a".to_string()], "b"));
    }

    // spec: OWN-008
    #[test]
    fn own_008_a_block_between_two_blank_lines_leaves_one_of_them() {
        let lines = ["a", "", OPEN, "x", CLOSE, "", "b", OPEN, "y", CLOSE, "", "c"];
        let spans = spans(&lines, &|_| false);
        assert_eq!(outside(&lines, &spans, 0), vec!["a", "", "b", "", "c"]);
        assert_eq!(outside(&lines, &spans, 1), vec!["", "b", "", "c"]);
    }
}
