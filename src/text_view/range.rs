//! The line range of a link to a text file (LINK-026): `![[file.rs#L10-L40]]`, `#L10` and `#L10-40`.

/// Lines of a file, counted from 1, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub start: usize,
    pub end: usize,
}

impl LineRange {
    /// The range a link's heading part names: `L10-L40` (GitHub's form), `L10-40`, `L10` (one line). The letter may be
    /// small. A reversed range is turned round and line 0 is line 1. None when the part is no range at all (a word,
    /// `L`, `L10-`, `L1-2-3`), which the caller shows as the whole file.
    pub fn parse(part: &str) -> Option<LineRange> {
        let rest = part.trim().strip_prefix(['L', 'l'])?;
        let (a, b) = match rest.split_once('-') {
            Some((a, b)) => (a, Some(b.strip_prefix(['L', 'l']).unwrap_or(b))),
            None => (rest, None),
        };
        let number = |s: &str| (!s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse::<usize>().unwrap_or(usize::MAX));
        let start = number(a)?;
        let end = match b {
            Some(b) => number(b)?,
            None => start,
        };
        let (start, end) = if start <= end { (start, end) } else { (end, start) };
        Some(LineRange { start: start.max(1), end: end.max(1) })
    }

    /// The range clamped to a file of `count` lines: the first and the last line that exist (both counted from 1).
    /// None when the file has no line in the range (it starts after the last line, or the file is empty).
    pub fn clamp(self, count: usize) -> Option<(usize, usize)> {
        (self.start <= count).then(|| (self.start, self.end.min(count)))
    }
}
