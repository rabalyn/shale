//! Where the lines of a text start, found once for a text (PERF-070, #1104).
//!
//! The frame asks which line a byte is on, how many lines the note has and where a line starts in dozens of
//! places (the raw lines, the folds, the callouts, the line numbers, the panels). Each of them counted the `\n`
//! from the top of the note, which in a note of 2 000 lines was a tenth of the cost of a key. The starts of the
//! lines are found once for a text and kept while it is the same (`text_memo::TextMemo`, which compares the text
//! with the copy it keeps, so no answer of another text is ever given); every question is then a binary search.

use crate::text_memo::TextMemo;
use std::cell::RefCell;
use std::sync::Arc;

/// A text shorter than this is counted again: that costs less than the memo (the same limit as the memo's).
const SHORT: usize = 200;

thread_local! {
    static STARTS: RefCell<TextMemo<Arc<Vec<usize>>>> = RefCell::default();
}

/// How many `\n` `bytes` holds: 64 bytes at a time, each a 0 or a 1 in a byte lane (a sum of 64 fits one), which the compiler adds with
/// vector instructions, about three times as fast as counting one at a time (EDIT-290).
pub fn count_newlines(bytes: &[u8]) -> usize {
    let (blocks, rest) = bytes.as_chunks::<64>();
    let whole: usize = blocks.iter().map(|b| usize::from(b.iter().map(|c| u8::from(*c == b'\n')).sum::<u8>())).sum();
    whole + rest.iter().filter(|c| **c == b'\n').count()
}

/// The byte where each line of `text` starts: 0, then the byte after each `\n`.
fn scan(text: &str) -> Arc<Vec<usize>> {
    let mut starts = Vec::with_capacity(text.len() / 40 + 1);
    starts.push(0);
    starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
    Arc::new(starts)
}

/// The starts of the lines of `text`, made once while the text stays the same.
fn starts_of(text: &str) -> Arc<Vec<usize>> {
    STARTS.with(|m| m.borrow_mut().get(text, scan))
}

/// How many times the starts of a text were made, not found (tests).
#[cfg(test)]
pub(crate) fn scans_made() -> usize {
    STARTS.with(|m| m.borrow().made)
}

/// The number of the line (from 0) that byte `byte` is on: the `\n` before it (a `byte` past the end is the end).
pub fn line_of(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    if text.len() < SHORT {
        return text.as_bytes()[..byte].iter().filter(|b| **b == b'\n').count();
    }
    starts_of(text).partition_point(|s| *s <= byte) - 1
}

/// How many lines `text` has: one more than its `\n`.
pub fn line_count(text: &str) -> usize {
    if text.len() < SHORT {
        return text.bytes().filter(|b| *b == b'\n').count() + 1;
    }
    starts_of(text).len()
}

/// The byte where the 0-based line `line` starts (the end of the text for a line past the last).
pub fn line_start(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    if text.len() < SHORT {
        return text.bytes().enumerate().filter(|(_, b)| *b == b'\n').nth(line - 1).map_or(text.len(), |(i, _)| i + 1);
    }
    starts_of(text).get(line).copied().unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_line_of(text: &str, byte: usize) -> usize {
        text.as_bytes()[..byte.min(text.len())].iter().filter(|b| **b == b'\n').count()
    }

    fn naive_line_start(text: &str, line: usize) -> usize {
        if line == 0 {
            return 0;
        }
        let mut n = 0;
        for (i, c) in text.char_indices() {
            if c == '\n' {
                n += 1;
                if n == line {
                    return i + 1;
                }
            }
        }
        text.len()
    }

    // spec: PERF-070
    #[test]
    fn perf_070_the_line_of_a_byte_the_count_and_the_start_of_a_line_are_those_of_a_count_from_the_top() {
        let pieces = ["a", "ä", "\n", "\n\n", "😀", "\r\n", " word ", "# h\n", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for round in 0..400 {
            let mut text = String::new();
            for _ in 0..(round % 60) * 3 {
                text.push_str(pieces[next(pieces.len())]);
            }
            for _ in 0..3 {
                // asked repeatedly, also for texts that are edited in between (the memo keeps the text it was made for)
                let byte = next(text.len() + 4);
                assert_eq!(line_of(&text, byte), naive_line_of(&text, byte), "{text:?} byte {byte}");
                let line = next(text.matches('\n').count() + 4);
                assert_eq!(line_start(&text, line), naive_line_start(&text, line), "{text:?} line {line}");
                assert_eq!(line_count(&text), text.matches('\n').count() + 1);
            }
        }
    }

    // spec: PERF-070
    #[test]
    fn perf_070_the_lines_of_a_text_are_found_once_however_often_it_is_asked_and_again_for_an_edited_one() {
        let text = "one line of text that is long enough to be kept\n".repeat(20);
        let before = scans_made();
        for byte in (0..text.len()).step_by(7) {
            line_of(&text, byte);
        }
        line_count(&text);
        line_start(&text, 3);
        assert_eq!(scans_made(), before + 1, "one scan for every question about one text");
        let edited = text.replacen("one", "two", 1);
        assert_eq!(line_of(&edited, 60), 1);
        assert_eq!(scans_made(), before + 2, "an edited text is scanned again");
        // a text of the same length with the same line count and another byte at the end
        let mut other = edited.clone();
        other.replace_range(other.len() - 1.., " ");
        assert_eq!(line_count(&other), 20);
        assert_eq!(scans_made(), before + 3);
    }
}
