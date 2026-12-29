//! The line numbers a person sees (EDIT-334): the lines of a note's text, counted from the first line after its front matter.
//! The front matter is what is said about the note, not a part of its text, so its lines have no number. Only what is shown:
//! places, ranges and files count the lines of the file. `front` is [`super::front_matter_lines`] of the note.

/// The number shown for the line `line` of the file (from 0); none in the front matter.
pub fn shown(front: usize, line: usize) -> Option<usize> {
    line.checked_sub(front).map(|line| line + 1)
}

/// The line of the file (from 0) that the shown number `number` names (0 is read as 1).
pub fn file_line(front: usize, number: usize) -> usize {
    front + number.saturating_sub(1)
}

/// The words that name the line `line` of the file in a list of hits: "line 3", or "properties" for one of the front matter.
pub fn label(front: usize, line: usize) -> String {
    shown(front, line).map_or_else(|| "properties".to_string(), |n| format!("line {n}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::front_matter_lines;

    // spec: EDIT-334
    #[test]
    fn edit_334_the_first_line_after_the_front_matter_is_line_one() {
        let front = front_matter_lines("---\ntitle: x\n---\n\ntext\n");
        assert_eq!(front, 3);
        assert_eq!([0, 2, 3, 4].map(|l| shown(front, l)), [None, None, Some(1), Some(2)], "a blank line after it is line 1");
        assert_eq!([0, 1, 2].map(|n| file_line(front, n)), [3, 3, 4]);
        assert_eq!([1, 4].map(|l| label(front, l)), ["properties", "line 2"]);
    }

    // spec: EDIT-334
    #[test]
    fn edit_334_a_front_matter_that_is_not_closed_is_text() {
        let front = front_matter_lines("---\ntitle: x\ntext\n");
        assert_eq!((shown(front, 0), file_line(front, 3), label(front, 2)), (Some(1), 2, "line 3".to_string()));
    }
}
