//! What is worked out of a text once, and found again while the text is the same (PERF-030): the
//! fenced lines of a note, its front matter. The window asks for these in many places of every
//! frame; a memo that compares the text with the copy it keeps answers all of them after the first,
//! and never with the answer of another text (a revision counter of the buffer could be missed by
//! one of the places that write it, this cannot). The comparison is a `memcmp`, which stops at the
//! first byte that differs and is far below the scan it saves (EDIT-104 does the same for the
//! parse of the editor).

/// How many texts are kept: the open note and the pieces of it that the assists ask about.
const KEPT: usize = 4;
/// A text shorter than this is scanned again (for a whole note): that costs less than the memo.
const MIN_LEN: usize = 200;
/// A text longer than this is not kept: a copy of it would weigh more than the scan saves. (A note of 100 000 lines is 5 MB: below the
/// limit it is scanned once for a change of it and not for every frame, EDIT-285.)
const MAX_LEN: usize = 16 << 20;

/// The answers for the last few texts, the newest first.
pub struct TextMemo<T> {
    kept: Vec<(String, T)>,
    /// a text shorter than this is scanned again
    min_len: usize,
    /// how many answers were made, not found (tests)
    #[cfg(test)]
    pub(crate) made: usize,
}

impl<T> Default for TextMemo<T> {
    fn default() -> Self {
        TextMemo::with_min(MIN_LEN)
    }
}

impl<T> TextMemo<T> {
    /// A memo that keeps texts of at least `min_len` bytes (the scan of a short text may cost no more than the comparison).
    pub fn with_min(min_len: usize) -> Self {
        TextMemo {
            kept: Vec::new(),
            min_len,
            #[cfg(test)]
            made: 0,
        }
    }
}

impl<T: Clone> TextMemo<T> {
    /// The answer for `text`: the kept one when `text` is the same text, else `make(text)`, which is kept.
    pub fn get(&mut self, text: &str, make: impl FnOnce(&str) -> T) -> T {
        self.get_with(text, |_| true, make)
    }

    /// [`TextMemo::get`] for an answer that depends on more than the text (the selection, a setting): a kept answer of the same
    /// text counts only while `current` says it answers the same question too, else `make(text)` takes its place.
    pub fn get_with(&mut self, text: &str, current: impl Fn(&T) -> bool, make: impl FnOnce(&str) -> T) -> T {
        if !(self.min_len..=MAX_LEN).contains(&text.len()) {
            #[cfg(test)]
            {
                self.made += 1;
            }
            return make(text);
        }
        let at = self.kept.iter().position(|(t, _)| t == text);
        if let Some(at) = at.filter(|at| current(&self.kept[*at].1)) {
            self.kept[..=at].rotate_right(1);
            return self.kept[0].1.clone();
        }
        #[cfg(test)]
        {
            self.made += 1;
        }
        let answer = make(text);
        match at {
            Some(at) => {
                self.kept[at].1 = answer.clone();
                self.kept[..=at].rotate_right(1);
            }
            None => {
                self.kept.truncate(KEPT - 1);
                self.kept.insert(0, (text.to_string(), answer.clone()));
            }
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PERF-030
    #[test]
    fn perf_030_the_same_text_is_answered_from_the_memo_and_another_text_is_never_given_its_answer() {
        let mut memo: TextMemo<usize> = TextMemo::default();
        let long = |c: char| c.to_string().repeat(MIN_LEN + 1);
        let (a, b) = (long('a'), long('b'));
        assert_eq!(memo.get(&a, str::len), MIN_LEN + 1);
        assert_eq!(memo.get(&a, |_| unreachable!("kept")), MIN_LEN + 1);
        assert_eq!(memo.made, 1);
        // the same length and another byte at the end is another text
        let mut c = a.clone();
        c.replace_range(c.len() - 1.., "b");
        assert_eq!(memo.get(&c, |t| t.matches('b').count()), 1);
        assert_eq!(memo.get(&a, |_| unreachable!("still kept")), MIN_LEN + 1);
        assert_eq!(memo.get(&b, |t| t.matches('b').count()), MIN_LEN + 1);
        assert_eq!(memo.made, 3);
        // only the last KEPT texts are kept
        for i in 0..KEPT {
            memo.get(&format!("{i}{}", long('x')), str::len);
        }
        let before = memo.made;
        memo.get(&a, str::len);
        assert_eq!(memo.made, before + 1, "the oldest text was dropped");
    }

    // spec: PERF-052
    #[test]
    fn perf_052_an_answer_that_depends_on_more_than_the_text_is_made_again_when_that_changes() {
        let mut memo: TextMemo<(usize, usize)> = TextMemo::default();
        let text = "t".repeat(MIN_LEN + 1);
        assert_eq!(memo.get_with(&text, |a| a.0 == 1, |t| (1, t.len())), (1, MIN_LEN + 1));
        assert_eq!(memo.get_with(&text, |a| a.0 == 1, |_| unreachable!("kept")), (1, MIN_LEN + 1));
        assert_eq!(memo.get_with(&text, |a| a.0 == 2, |t| (2, t.len() + 1)), (2, MIN_LEN + 2), "the same text, another question");
        assert_eq!(memo.get_with(&text, |a| a.0 == 2, |_| unreachable!("the new answer is kept")), (2, MIN_LEN + 2));
        assert_eq!(memo.kept.len(), 1, "one copy of the text");
        assert_eq!(memo.made, 2);
    }

    // spec: PERF-030
    #[test]
    fn perf_030_a_short_text_is_not_kept_and_a_huge_one_neither() {
        let mut memo: TextMemo<usize> = TextMemo::default();
        memo.get("short", str::len);
        memo.get("short", str::len);
        assert_eq!(memo.made, 2);
        let huge = "x".repeat(MAX_LEN + 1);
        memo.get(&huge, str::len);
        memo.get(&huge, str::len);
        assert_eq!(memo.made, 4);
    }
}
