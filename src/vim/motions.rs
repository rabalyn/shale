//! Lines, words and the motions of vim-lite on a char slice (EDIT-011, EDIT-300).

use crate::markdown;

pub(super) fn line_start(c: &[char], pos: usize) -> usize {
    let pos = pos.min(c.len());
    c[..pos].iter().rposition(|&x| x == '\n').map(|i| i + 1).unwrap_or(0)
}

/// Index of the line break ending the line (or the text length).
pub(super) fn line_end(c: &[char], pos: usize) -> usize {
    let pos = pos.min(c.len());
    c[pos..].iter().position(|&x| x == '\n').map(|i| pos + i).unwrap_or(c.len())
}

/// The last character of the line (the line start on an empty line).
pub(super) fn last_on_line(c: &[char], pos: usize) -> usize {
    let (s, e) = (line_start(c, pos), line_end(c, pos));
    if e > s {
        e - 1
    } else {
        s
    }
}

pub(super) fn first_non_blank(c: &[char], pos: usize) -> usize {
    let (s, e) = (line_start(c, pos), line_end(c, pos));
    (s..e).find(|&i| !c[i].is_whitespace()).unwrap_or(s)
}

/// Where the cursor may stand in normal mode: on a character of its line, not on the break.
pub(super) fn clamp_normal(c: &[char], pos: usize) -> usize {
    let pos = pos.min(c.len());
    pos.min(last_on_line(c, pos))
}

/// 0 = blank, 1 = word character, 2 = other symbol (for `w`/`b`); for WORDs only blank or not.
pub(super) fn class(ch: char, big: bool) -> u8 {
    if ch.is_whitespace() {
        0
    } else if big || ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

/// Start of the next word; at the end of the text it is the text length (an operator needs that).
fn word_forward_raw(c: &[char], pos: usize, big: bool) -> usize {
    if c.is_empty() {
        return 0;
    }
    let mut i = pos;
    let k = class(c[i.min(c.len() - 1)], big);
    if k != 0 {
        while i < c.len() && class(c[i], big) == k {
            i += 1;
        }
    }
    while i < c.len() && class(c[i], big) == 0 {
        // an empty line is a stop too
        if c[i] == '\n' && i + 1 < c.len() && c[i + 1] == '\n' && i + 1 > pos {
            return i + 1;
        }
        i += 1;
    }
    i
}

/// `w` after an operator: when the last word moved over ends its line, the text ends there and does not take the line break and
/// the blanks of the next line along (as in vim).
fn word_forward_op(c: &[char], pos: usize, big: bool) -> usize {
    let to = word_forward_raw(c, pos, big);
    let Some(&ch) = c.get(pos) else { return to };
    let k = class(ch, big);
    if k == 0 {
        return to;
    }
    let mut end = pos;
    while end < c.len() && class(c[end], big) == k {
        end += 1;
    }
    if c[end..to.max(end)].contains(&'\n') {
        end
    } else {
        to
    }
}

fn word_backward(c: &[char], pos: usize, big: bool) -> usize {
    if pos == 0 || c.is_empty() {
        return 0;
    }
    let mut i = pos - 1;
    while i > 0 && class(c[i], big) == 0 {
        i -= 1;
    }
    let k = class(c[i], big);
    while i > 0 && class(c[i - 1], big) == k && k != 0 {
        i -= 1;
    }
    i
}

/// The last character of the word the cursor is in, or of the next one when it is on a word's last character already.
fn word_end(c: &[char], pos: usize, big: bool) -> usize {
    let n = c.len();
    let mut i = pos + 1;
    while i < n && class(c[i], big) == 0 {
        i += 1;
    }
    if i >= n {
        return pos.min(n.saturating_sub(1));
    }
    let k = class(c[i], big);
    while i + 1 < n && class(c[i + 1], big) == k {
        i += 1;
    }
    i
}

/// `cw`: changes up to the end of the word (not the blanks after it); on a word's last character only that one.
fn word_end_for_change(c: &[char], pos: usize, big: bool, n: usize) -> usize {
    let mut i = pos;
    for k in 0..n {
        let k0_at_end = k == 0 && c.get(i + 1).is_none_or(|&x| class(x, big) != class(c[i], big));
        if !k0_at_end {
            i = word_end(c, i, big);
        }
    }
    i
}

/// Start of line `n` (0-based, clamped to the last line).
pub(super) fn line_n(c: &[char], n: usize) -> usize {
    let mut start = 0;
    for _ in 0..n {
        match c[start..].iter().position(|&x| x == '\n') {
            Some(i) => start += i + 1,
            None => break,
        }
    }
    start
}

pub(super) fn char_range_text(text: &str, a: usize, b: usize) -> String {
    text.chars().skip(a).take(b.saturating_sub(a)).collect()
}

pub(super) fn replace_chars(text: &mut String, a: usize, b: usize, with: &str) {
    let (ba, bb) = (markdown::char_to_byte(text, a), markdown::char_to_byte(text, b));
    text.replace_range(ba..bb, with);
}

/// What a motion covers when an operator uses it (EDIT-301).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// up to, not including, the target
    Exclusive,
    /// up to and including the target
    Inclusive,
    /// whole lines
    Linewise,
}

/// The most a count repeats a motion (a count of 99999999 must not freeze the app).
pub(super) const MAX_COUNT: usize = 100_000;

/// Where motion `ch` (`g` is `gg`) goes from `pos`, `n` times (`n` is the count as typed, `None` without one). `col` is the column
/// that `j` and `k` keep. `op`: an operator uses the motion, so `l` and `$` may reach the line break and `w` stops at the end of a
/// line. None: the motion cannot be done (an operator then does nothing).
pub(super) fn motion(c: &[char], pos: usize, ch: char, n: Option<usize>, col: usize, op: bool) -> Option<(usize, Kind)> {
    let times = n.unwrap_or(1).clamp(1, MAX_COUNT);
    let r = |f: &dyn Fn(usize) -> usize| (0..times).fold(pos, |at, _| f(at));
    let big = ch.is_ascii_uppercase();
    Some(match ch {
        'l' if op => ((pos + times).min(line_end(c, pos)), Kind::Exclusive),
        'h' => (pos.saturating_sub(times).max(line_start(c, pos)), Kind::Exclusive),
        'l' => ((pos + times).min(last_on_line(c, pos)).max(pos), Kind::Exclusive),
        'j' | 'k' => return line_motion(c, pos, ch == 'j', times, col, op),
        'w' | 'W' if op => (word_forward_op(c, (1..times).fold(pos, |at, _| word_forward_raw(c, at, big)), big), Kind::Exclusive),
        'w' | 'W' => (r(&|at| word_forward_raw(c, at, big)).min(c.len().saturating_sub(1)), Kind::Exclusive),
        'b' | 'B' => (r(&|at| word_backward(c, at, big)), Kind::Exclusive),
        'e' | 'E' => (r(&|at| word_end(c, at, big)), Kind::Inclusive),
        '0' | super::HOME => (line_start(c, pos), Kind::Exclusive),
        '^' => (first_non_blank(c, pos), Kind::Exclusive),
        '$' => {
            let mut at = pos;
            for _ in 1..times {
                let e = line_end(c, at);
                if e >= c.len() {
                    break;
                }
                at = e + 1;
            }
            (if op { line_end(c, at) } else { last_on_line(c, at) }, Kind::Exclusive)
        }
        // (a count names the number the gutter shows; without one they go to the last and the first line of the note, EDIT-334)
        'G' => (line_n(c, n.map_or(usize::MAX, |n| numbered_line(c, n)).min(c.len())), Kind::Linewise),
        // Ctrl+End: the last character of the note, or of the line a count names
        super::NOTE_END => (last_on_line(c, line_n(c, n.map_or(usize::MAX, |n| numbered_line(c, n)).min(c.len()))), Kind::Inclusive),
        'g' | super::NOTE_START => (line_n(c, n.map_or(0, |n| numbered_line(c, n)).min(c.len())), Kind::Linewise),
        _ => return None,
    })
}

/// The line of the text (from 0) that the number `number` of the gutter names (EDIT-334).
fn numbered_line(c: &[char], number: usize) -> usize {
    let text: String = c.iter().collect();
    markdown::line_numbers::file_line(markdown::front_matter_lines(&text), number)
}

/// `j` / `k`, `times` lines, as far as there are lines (an operator needs one line at least).
fn line_motion(c: &[char], pos: usize, down: bool, times: usize, col: usize, op: bool) -> Option<(usize, Kind)> {
    let mut at = line_start(c, pos);
    let mut moved = false;
    for _ in 0..times {
        let next = if down {
            let e = line_end(c, at);
            (e < c.len()).then_some(e + 1)
        } else {
            (at > 0).then(|| line_start(c, at - 1))
        };
        match next {
            Some(t) => {
                at = t;
                moved = true;
            }
            None => break,
        }
    }
    if op && !moved {
        return None;
    }
    let to = if moved { at.saturating_add(col).min(last_on_line(c, at)) } else { pos };
    Some((to, if op { Kind::Linewise } else { Kind::Exclusive }))
}

/// The end of the change for `cw` / `cW` (an inclusive motion), `None` for other keys.
pub(super) fn change_word(c: &[char], pos: usize, ch: char, n: Option<usize>) -> Option<(usize, Kind)> {
    let on_word = c.get(pos).is_some_and(|&x| class(x, ch == 'W') != 0);
    (matches!(ch, 'w' | 'W') && on_word).then(|| (word_end_for_change(c, pos, ch == 'W', n.unwrap_or(1).clamp(1, MAX_COUNT)), Kind::Inclusive))
}
