//! Where a place of the shown part of a note is in the note (EDIT-507): the preview draws a copy that may begin at a heading and may be
//! older than the note, so a byte of the copy is found again by its line before anything is written there.

use crate::markdown::{front_matter_lines, lines_with_offsets};

/// The note a shown part was taken from, and where the part begins in it.
#[derive(Clone, Debug)]
pub struct Source {
    /// the whole note as it was
    pub note: String,
    /// the line of the note the part begins with
    pub start: usize,
}

impl Source {
    /// The byte of the note as it is `now` that the byte `at` of the shown `part` stands for (its lines each end with a line break); none when that
    /// is not certain. In the note the part was taken from it is the same line. In a changed one it is the line that reads the same, when the note had and has only one; else the line
    /// at the same distance behind the part's heading (behind the properties, for a part from the top), when nothing between the two changed and as many lines read the same as before.
    pub fn place_in(&self, now: &str, part: &str, at: usize) -> Option<usize> {
        let before = part.get(..at)?;
        let line = self.start + before.matches('\n').count();
        let col = at - before.rfind('\n').map_or(0, |n| n + 1);
        let then = lines_with_offsets(&self.note);
        let shown = then.get(line)?.1;
        // (the part is cut with a mark of its own, which is no line of the note)
        if part[at - col..].split('\n').next() != Some(shown) {
            return None;
        }
        if now == self.note {
            return Some(then[line].0 + col);
        }
        let lines = lines_with_offsets(now);
        let only = |lines: &[(usize, &str)], text: &str| {
            let mut same = lines.iter().enumerate().filter(|(_, l)| l.1 == text).map(|(i, _)| i);
            same.next().filter(|_| same.next().is_none())
        };
        if let Some(i) = only(&then, shown).and(only(&lines, shown)) {
            return Some(lines[i].0 + col);
        }
        let count = |lines: &[(usize, &str)]| lines.iter().filter(|l| l.1 == shown).count();
        if count(&then) != count(&lines) {
            return None;
        }
        let (from, to) = match self.start {
            0 => (front_matter_lines(&self.note), front_matter_lines(now)),
            start => (only(&then, then[start].1)?, only(&lines, then[start].1)?),
        };
        let between = then.get(from..=line)?;
        let same = lines.get(to..to + between.len())?;
        between.iter().zip(same).all(|(a, b)| a.1 == b.1).then(|| same.last().map(|l| l.0 + col)).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::Source;

    /// What finds a byte of the part of `note` from line `start` on in the note as it is now, and the byte in the part of the mark of the `nth` line that reads `line`.
    fn part(note: &str, start: usize, line: &str, nth: usize) -> (impl Fn(&str, usize) -> Option<usize>, usize) {
        let text: String = note.lines().skip(start).map(|l| format!("{l}\n")).collect();
        let at = text.match_indices(line).nth(nth).expect("the line is shown").0 + 3;
        let source = Source { note: note.into(), start };
        (move |now: &str, at| source.place_in(now, &text, at), at)
    }

    /// The line of `text` that holds the byte `at`, by its number.
    fn line_of(text: &str, at: Option<usize>) -> Option<usize> {
        at.map(|at| text[..at].matches('\n').count())
    }

    const NOTE: &str = "top\n## One\n- [ ] call\n## Two\n- [ ] call\n- [ ] call\n- [ ] write\n";

    // spec: EDIT-507
    #[test]
    fn edit_507_in_the_note_it_was_taken_from_a_place_is_the_same_line_also_with_windows_line_breaks() {
        for note in [NOTE.to_string(), NOTE.replace('\n', "\r\n")] {
            for (nth, line) in [(0, 4), (1, 5)] {
                // the break: in `place_in` answer `at` itself
                let (p, at) = part(&note, 3, "- [ ] call", nth);
                let found = p(&note, at);
                assert_eq!(line_of(&note, found), Some(line));
                assert_eq!(&note[found.unwrap() - 1..found.unwrap() + 2], "[ ]");
            }
        }
    }

    // spec: EDIT-507
    #[test]
    fn edit_507_in_a_changed_note_a_line_is_found_by_its_text_or_by_its_place_behind_the_heading_or_not_at_all() {
        let moved = format!("---\ncreated: 2026-01-01\n---\nmore\n{NOTE}");
        let (p, at) = part(NOTE, 3, "- [ ] write", 0);
        assert_eq!(line_of(&moved, p(&moved, at)), Some(10), "the only line that reads so");
        let (p, at) = part(NOTE, 3, "- [ ] call", 1);
        assert_eq!(line_of(&moved, p(&moved, at)), Some(9), "the second of the same lines behind the heading");
        // something came between the heading and the line: which of the same lines it was is not known
        // the break: in `place_in` leave out the comparison of `count`
        let between = NOTE.replace("## Two\n", "## Two\n- [ ] call\n");
        assert_eq!(p(&between, at), None);
        // the break: in `place_in` leave out the comparison of the lines between
        assert_eq!(p(&NOTE.replace("## Two\n", "## Two\n- [ ] new\n"), at), None);
        // the heading is there twice, or gone
        assert_eq!(p(&format!("## Two\n- [ ] call\n- [ ] call\n{NOTE}"), at), None);
        assert_eq!(p(&NOTE.replace("## Two", "## Three"), at), None);
        // the line is gone, or one of two is left: no other one takes its place
        let (w, at) = part(NOTE, 3, "- [ ] write", 0);
        assert_eq!(w(&NOTE.replace("- [ ] write\n", ""), at), None);
        let (one, at) = part("- [ ] a\nx\n- [ ] a\n", 0, "- [ ] a", 1);
        assert_eq!(one("y\n- [ ] a\n", at), None, "two before, one now");
    }

    // spec: EDIT-507
    #[test]
    fn edit_507_a_part_from_the_top_counts_behind_the_properties() {
        let (p, at) = part("- [ ] a\n- [ ] a\n", 0, "- [ ] a", 1);
        let now = "---\ncreated: 2026-01-01\n---\n- [ ] a\n- [ ] a\n";
        assert_eq!(line_of(now, p(now, at)), Some(4));
        assert_eq!(p("", at), None);
        assert_eq!(p(now, 999), None, "no place of the part");
    }
}
